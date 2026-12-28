//! 原生桌宠：layer-shell 透明窗口、多实例 `PetWorld`/`PetInstance`、配置驱动尺寸与落位、
//! 随机动画链、点击回应、睡觉状态机、拖拽物理、气泡与工作状态驱动、pet pack（M9.5）。
//!
//! 每个实例独立持有 `PetPlayer` 与动画/睡眠/走位状态；所有窗口共享一个 12ms 主循环定时器。
//! 没有任何可用实例时 `PetWorld::try_start` 返回 `None`，由 `main.rs` 回退到 M6 悬浮徽章。

pub use bot_glance_core::pet_assets as assets;
pub mod balance;
pub mod bubble;
pub mod config;
pub mod download;
pub mod flow;
pub mod font;
pub mod geometry;
pub mod lines;
pub mod memes;
pub mod menu;
pub mod motion;
pub mod physics;
pub mod pickers;
pub mod player;
pub mod progress;
pub mod quota;
pub mod sleep;
pub use bot_glance_core::status;
pub mod walk;
pub mod watch;
pub(crate) mod wayland_input;

use self::balance::BalanceReading;
use self::bubble::{BubbleSlot, BubbleSlotInput, BubbleState, LocalSay};
#[cfg(test)]
use self::config::PositionSpec;
use self::config::{Animations, EntryConfig, Facing, PetInstanceConfig, PetRoots};
use self::flow::{AnimationFlow, ClickDispatch, FlowPort, MoveOutcome, SquashPort};
use self::font as pet_font;
use self::geometry::{displays as gd, HitRect, PetMetrics, Rect};
use self::menu::{MenuCommand, MenuLeaf, MenuNode};
use self::motion::{
    resolve_collisions, CollisionArena, CollisionBody, DragController, FlightDriver, FlightStep,
    MotionCtx, PointerButton, PositionFollow, SquashState, TiltState,
};
use self::physics::{ThrowState, SQ_SQUASH};
use self::player::{EndMode, PetPlayer};
use self::sleep::{SleepMachine, SleepPhase, SleepState};
use self::status::{WorkState, WorkStatusSnapshot};
use self::walk::{WalkCommit, WalkCtx, WalkDriver};
use self::watch::{ActivityProbe, NoActivityProbe, WatchInput, WatchOutput, WorkStatusMachine};
use crate::backend_runtime::PetReactionBehavior;
use crate::config::Config;
use crate::displays::{self, MonitorInfo, MonitorTracker};
use crate::dsh_client::{BridgeEvent, BridgeStatus, FallbackUpdate, SessionEvent, WorkStreamMsg};
use crate::i18n;
use crate::widget::Actions;
use bot_glance_backend_api::progress::ProgressList;
use bot_glance_core::backend::{BackendId, BotEvent, BotRunState, PetAction};
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// 合成器里认出桌宠窗口的名字；niri 的 layer 规则可按它匹配。
const NAMESPACE: &str = "bot-glance-pet";

/// 表情包面板里的缩略图边长（px）：固定尺寸，与桌宠大小解耦。
const MEME_THUMB_PX: i32 = 72;

/// 原生桌宠气泡底边探入 16:9 画布顶部的比例（640×360 画布下约 y = 32px）。
/// 上游 `0.108`（y ≈ 69px）在无外边距 GTK 气泡下会压住角色头顶呆毛与头饰（`HIT_BOX.1 = 50`），
/// 上移到 `0.050` 留出干净呼吸间隙，同时避免远离角色。
const BUBBLE_OVERLAP_RATIO: f64 = 0.050;

/// 气泡底部小尖角（对话气泡感）的绘制尺寸（逻辑像素）：宽 24、高 9，水平居中贴在气泡底边。
/// 尖角占住 `bubble_strip_bottom` 下方这 9px，气泡本体因此自然上移同样的高度。
const BUBBLE_TAIL_WIDTH: i32 = 24;
const BUBBLE_TAIL_HEIGHT: i32 = 9;

fn bubble_strip_bottom(layout: &PetLayout) -> i32 {
    (layout.body_offset.1 + layout.body_size.0 * BUBBLE_OVERLAP_RATIO)
        .round()
        .max(1.0) as i32
}

/// 气泡底部小尖角的控件：尺寸固定、不吃指针事件、自身不带背景，颜色交给 `.dsh-pet-tail` 的
/// CSS `color`（与气泡背景同色的令牌），所以明暗主题切换时自动跟随。
fn create_bubble_tail() -> gtk4::DrawingArea {
    let tail = gtk4::DrawingArea::new();
    tail.set_content_width(BUBBLE_TAIL_WIDTH);
    tail.set_content_height(BUBBLE_TAIL_HEIGHT);
    // GtkDrawingArea 的 content size 不参与 GtkWidget.measure；显式 size request 才能把这个绘制盒
    // 真正占进气泡列的布局（也保证列表组件不会被尖角挤动）。
    tail.set_size_request(BUBBLE_TAIL_WIDTH, BUBBLE_TAIL_HEIGHT);
    tail.set_halign(gtk4::Align::Center);
    tail.set_valign(gtk4::Align::Start);
    tail.set_can_target(false);
    tail.add_css_class("dsh-pet-tail");
    tail.set_draw_func(draw_bubble_tail);
    tail.set_visible(false);
    tail
}

/// 画气泡底部的小尖角：上边整条贴住气泡底边，左右边缘内收成柔和的凹曲线，尖端略带圆角。
///
/// 颜色取 `.dsh-pet-tail` 的 `color`（`style.rs` 把令牌 `{surface}` 绑在这条规则上，与气泡背景同色），
/// 所以明暗主题切换时自动跟随，不需要在这里判断主题。
fn draw_bubble_tail(area: &gtk4::DrawingArea, cr: &gtk4::cairo::Context, width: i32, height: i32) {
    paint_bubble_tail(cr, area.color(), width, height);
}

/// 尖角的实际绘制（与取色分开，测试里可以直接画到 ImageSurface 上验证几何）。
fn paint_bubble_tail(cr: &gtk4::cairo::Context, color: gtk4::gdk::RGBA, width: i32, height: i32) {
    let width = f64::from(width).max(1.0);
    let height = f64::from(height).max(1.0);
    cr.set_source_rgba(
        f64::from(color.red()),
        f64::from(color.green()),
        f64::from(color.blue()),
        f64::from(color.alpha()),
    );
    let center = width / 2.0;
    let half = width / 2.0;
    // 顶边画到控件框外 1px：自身裁剪给出硬边，避免与气泡底边之间露出一行半透明发丝缝。
    let top = -1.0;
    let tip = (height * 0.18).max(1.0);
    let tip_y = height - tip;
    cr.new_path();
    cr.move_to(center - half, top);
    cr.line_to(center + half, top);
    // 右边缘：先保持气泡底边的宽度再向内收，收势沿着曲线走到尖端。
    cr.curve_to(
        center + half,
        height * 0.55,
        center + half * 0.35,
        height * 0.78,
        center + tip,
        tip_y,
    );
    // 圆润的尖端：两个控制点压在控件下沿，尖端不会越出绘制区。
    cr.curve_to(
        center + tip * 0.5,
        height,
        center - tip * 0.5,
        height,
        center - tip,
        tip_y,
    );
    // 左边缘是右边缘的镜像。
    cr.curve_to(
        center - half * 0.35,
        height * 0.78,
        center - half,
        height * 0.55,
        center - half,
        top,
    );
    cr.close_path();
    let _ = cr.fill();
}

/// 图片平移（角色在窗口内的局部偏移）与朝向/倾斜/挤压合成矩阵：主窗口与跨屏辅助窗口共用同一公式。
fn pet_picture_matrix(
    facing: Facing,
    tilt_deg: f64,
    scale_y: Option<f64>,
    half: (f64, f64),
    offset: (f64, f64),
) -> gtk4::gsk::Transform {
    let affine = if tilt_deg == 0.0 && facing == Facing::Left && scale_y.is_none() {
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
    } else {
        let transform = physics::pet_transform(facing, tilt_deg, scale_y);
        physics::pet_transform_affine(&transform, half.0, half.1)
    };
    gtk4::gsk::Transform::new().matrix_2d(
        affine[0] as f32,
        affine[1] as f32,
        affine[2] as f32,
        affine[3] as f32,
        (affine[4] + offset.0) as f32,
        (affine[5] + offset.1) as f32,
    )
}

/// 提醒条锚点：在主实例 body 之上预留气泡上移后的净空，并在气泡已显示时包住其顶边，
/// 防止提醒条与对话气泡重叠，同时保留底边用于贴屏顶时下翻到脚下。
fn toast_anchor_for(
    body: (i32, i32, i32, i32),
    bubble: Option<(i32, i32, i32, i32)>,
) -> (i32, i32, i32, i32) {
    let reserve = (f64::from(body.2)
        * (pet_font::BUBBLE_OVERLAP_RATIO - BUBBLE_OVERLAP_RATIO).max(0.0))
    .round() as i32;
    let mut top = body.1 - reserve;
    if let Some((_, by, _, bh)) = bubble {
        if bh > 0 {
            top = top.min(by);
        }
    }
    let bottom = body.1 + body.3;
    (body.0, top, body.2, (bottom - top).max(1))
}

static NEXT_BUBBLE_CLASS: AtomicU64 = AtomicU64::new(0);

/// 主线程取帧的轮询间隔（约 60–83Hz，足够 24fps 动画）。
const FRAME_POLL_INTERVAL: Duration = Duration::from_millis(12);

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
/// 按 `pet.selected` 过滤实例：空字符串显示全部；找不到已选 id 时告警并退回全部。
fn select_pets(pets: Vec<PetInstanceConfig>, selected: &str) -> Vec<PetInstanceConfig> {
    let selected = selected.trim();
    if selected.is_empty() {
        return pets;
    }
    if pets.iter().any(|pet| pet.id == selected) {
        log::info!("pet: showing only selected pet {selected:?}");
        pets.into_iter().filter(|pet| pet.id == selected).collect()
    } else {
        log::warn!("pet: selected pet {selected:?} not found; showing all desktop pets");
        pets
    }
}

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

/// 实例窗口布局：窗口覆盖所属显示器整屏并固定在局部 margin (0,0)；`body_box` 为全局身体盒坐标，
/// `body_offset`/`hit_rect` 为相对所属显示器原点（窗口局部）的坐标。
#[derive(Clone, Debug, PartialEq)]
pub struct PetLayout {
    pub size: f64,
    pub body_size: (f64, f64),
    pub window_size: (f64, f64),
    pub body_offset: (f64, f64),
    pub window_pos: (i32, i32),
    pub body_box: (f64, f64),
    /// 相对窗口原点（所属显示器局部原点）的命中区。
    pub hit_rect: HitRect,
}

#[derive(Clone, Debug)]
struct AnimState {
    current_anim: String,
    once: bool,
    seq: u64,
    facing: Facing,
    /// `stopLoopingFront` 请求：当前这段播完即停（不改 once/key，避免重播）。
    force_once: bool,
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
    memes: &'a [memes::MemeEntry],
    metrics: PetMetrics,
    walk_space: gd::WalkAreaSpace,
    fixed_enabled: bool,
    frozen: bool,
    work_status_enabled: bool,
    work_status: WorkStatusSnapshot,
    anim: &'a mut AnimState,
    sleep: &'a RefCell<SleepMachine>,
    walk: &'a mut WalkDriver,
    box_pos: (f64, f64),
    is_flying: bool,
    pending_squash: &'a Cell<bool>,
    rng_state: &'a Cell<u64>,
    last_whisper: &'a RefCell<Option<String>>,
    bubble: &'a RefCell<BubbleState>,
    now: Instant,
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
        Some(&self.work_status)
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
        self.anim.force_once = false;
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
        let global_center = (
            self.box_pos.0 + self.metrics.half_w,
            self.box_pos.1 + self.metrics.half_h,
        );
        let space = &self.walk_space;
        let center = space.local_center(global_center);
        let facing = self.anim.facing;
        let mut played: Option<String> = None;
        let mut committed: Option<WalkCommit> = None;
        let outcome = {
            let mut ctx = WalkCtx {
                metrics: self.metrics,
                viewport: space.size,
                center,
                facing,
                moves: &self.entry.animations.moves,
                is_flying: self.is_flying,
                areas: Some(space.local_areas.clone()),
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
        self.bubble.borrow_mut().show_whisper(
            &LocalSay {
                text: text.to_owned(),
                image: image.map(str::to_owned),
                url: url.map(str::to_owned),
                duration: duration_ms,
                anim: None,
            },
            self.now,
        );
        log::debug!(
            "pet[{}]: whisper {:?} (image={:?}, url={:?}, duration={duration_ms:?})",
            self.id,
            truncate_text(text),
            image,
            url
        );
    }

    fn hide_work(&mut self) {
        self.bubble.borrow_mut().hide_work();
    }

    fn log(&self, message: &str) {
        log::info!("pet[{}]: {message}", self.id);
    }

    fn report(&mut self, message: &str) {
        log::debug!("pet[{}]: report {message}", self.id);
    }

    fn work_status_enabled(&self) -> bool {
        self.work_status_enabled
    }

    fn work_texts(&self) -> &[Vec<String>] {
        &self.entry.work_status_texts
    }

    fn update_work_text(&mut self, text: Option<String>) {
        self.bubble.borrow_mut().update_work_text(text);
    }

    fn work_memes(&self) -> Vec<String> {
        self.memes.iter().map(|entry| entry.name.clone()).collect()
    }

    fn update_work_image(&mut self, image: Option<String>) {
        self.bubble.borrow_mut().update_work_image(image);
    }

    fn light_work(&mut self, terminal: bool) {
        self.bubble.borrow_mut().light_work(terminal, self.now);
    }

    fn reset_work(&mut self) {
        self.bubble.borrow_mut().reset_work();
    }

    fn stop_looping_front(&mut self) {
        self.anim.force_once = true;
    }
}

impl SquashPort for PetPort<'_> {
    fn mark_squash(&mut self) {
        self.pending_squash.set(true);
    }
}

/// 实例运动状态：每字段独立 `RefCell`，避免回调期间嵌套借用。
struct MotionState {
    drag: RefCell<DragController>,
    flight: RefCell<FlightDriver>,
    squash: RefCell<SquashState>,
    tilt: RefCell<TiltState>,
    position_follow: RefCell<PositionFollow>,
    box_pos: Cell<(f64, f64)>,
    velocity: Cell<(f64, f64)>,
}

impl MotionState {
    fn new(box_pos: (f64, f64)) -> Self {
        Self {
            drag: RefCell::new(DragController::new()),
            flight: RefCell::new(FlightDriver::new()),
            squash: RefCell::new(SquashState::new()),
            tilt: RefCell::new(TiltState::new()),
            position_follow: RefCell::new(PositionFollow::new()),
            box_pos: Cell::new(box_pos),
            velocity: Cell::new((0.0, 0.0)),
        }
    }
}

/// 驱动协议 `state` 快照里的单只桌宠事实（`driver/gtk.rs` 再转成协议结构）。
#[derive(Clone, Debug, PartialEq)]
pub struct PetDriverFacts {
    pub id: String,
    pub sleeping: bool,
    /// 角色本体左上角在屏幕上的位置（逻辑像素）。
    pub position: (f64, f64),
    pub animation: Option<String>,
    /// 当前说话气泡（whisper）。
    pub bubble_text: Option<String>,
    pub bubble_image: Option<String>,
    /// 当前工作气泡文字。
    pub work_bubble: Option<String>,
}

/// 驱动协议点播动画的结果。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PetAnimOutcome {
    Played,
    UnknownPet,
    UnknownAnimation,
}

/// 原生桌宠实例。
pub struct PetInstance {
    world: Weak<PetWorld>,
    config: PetInstanceConfig,
    roots: PetRoots,
    screen: (i32, i32),
    bound_area: Cell<Rect>,
    monitor_key: RefCell<Option<String>>,
    applied_window_size: Cell<(i32, i32)>,
    layer_name: &'static str,
    window: gtk4::Window,
    fixed: gtk4::Fixed,
    picture: gtk4::Picture,
    spill_window: gtk4::Window,
    spill_fixed: gtk4::Fixed,
    spill_picture: gtk4::Picture,
    spill_presented: Cell<bool>,
    spill_monitor_key: RefCell<Option<String>>,
    bubble_strip: gtk4::Box,
    /// 气泡旁的只读清单：展开按钮 + 清单面板（挂在与气泡同一条 strip 里）。
    progress_ui: Rc<progress::ProgressUi>,
    bubble_box: gtk4::Box,
    /// 气泡本体与底部小尖角的紧贴容器（spacing 0，挂在 `bubble_strip` 的内容列里）。
    bubble_column: gtk4::Box,
    /// 气泡底部小尖角：自己不吃指针事件，显隐由 `set_bubble_visible` 与气泡本体一起切换。
    bubble_tail: gtk4::DrawingArea,
    bubble_picture: gtk4::Picture,
    bubble_text: gtk4::Stack,
    bubble_labels: [gtk4::Label; 2],
    bubble_provider: gtk4::CssProvider,
    available_idles: Vec<String>,
    anim: RefCell<AnimState>,
    sleep: RefCell<SleepMachine>,
    flow: RefCell<AnimationFlow>,
    walk: RefCell<WalkDriver>,
    motion: MotionState,
    layout: RefCell<PetLayout>,
    player: RefCell<PlayerSlot>,
    work_status: RefCell<WorkStatusSnapshot>,
    bubble_state: RefCell<BubbleState>,
    /// 已加载到 `bubble_picture` 的表情包名称（避免同一张图每帧重新读盘解码）。
    bubble_image_key: RefCell<Option<String>>,
    /// 可用本地表情包目录（描述表 + 存在的 png；缺图条目不进目录）。
    memes: Vec<memes::MemeEntry>,
    meme_popup: RefCell<Option<gtk4::Popover>>,
    bubble_rect: Cell<Option<(i32, i32, i32, i32)>>,
    /// 进度按钮与展开面板的命中矩形（随可见性更新，进同一份 Wayland 输入区）。
    progress_rects: RefCell<Vec<(i32, i32, i32, i32)>>,
    bubble_clickable: Cell<bool>,
    balance_manual: Cell<bool>,
    frozen: Cell<bool>,
    pending_squash: Cell<bool>,
    squash_count: Cell<u64>,
    last_whisper: RefCell<Option<String>>,
    last_about: RefCell<Option<String>>,
    last_transform: RefCell<Option<(Facing, f64, Option<f64>)>>,
    menu_popup: RefCell<Option<gtk4::PopoverMenu>>,
    about_popup: RefCell<Option<Rc<AboutPopup>>>,
    rng_state: Cell<u64>,
    walk_clock: Cell<Option<Instant>>,
    layout_dirty: Cell<bool>,
    input_region_applied: Rc<Cell<bool>>,
    applied_region: RefCell<Vec<(i32, i32, i32, i32)>>,
    crop_mode: Rc<Cell<bool>>,
}

fn meme_texture(pixels: &gtk4::gdk_pixbuf::Pixbuf) -> gtk4::gdk::MemoryTexture {
    let format = if pixels.has_alpha() {
        gtk4::gdk::MemoryFormat::R8g8b8a8
    } else {
        gtk4::gdk::MemoryFormat::R8g8b8
    };
    gtk4::gdk::MemoryTexture::new(
        pixels.width(),
        pixels.height(),
        format,
        &pixels.read_pixel_bytes(),
        pixels.rowstride() as usize,
    )
}

impl PetInstance {
    fn new(
        world: Weak<PetWorld>,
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
            bound_area,
            monitor_key,
            monitor: initial_monitor,
            rng_seed,
        } = initial;
        crate::style::install_shared();
        let window = gtk4::Window::new();
        let window_title = i18n::t("pa.pet.window_title");
        window.set_title(Some(&window_title));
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
        // 初次映射前明确绑定显示器，避免先在默认输出映射后再重映射。
        displays::bind_window_monitor(&window, initial_monitor.as_ref());
        window.set_margin(Edge::Left, layout.window_pos.0);
        window.set_margin(Edge::Top, layout.window_pos.1);

        let fixed = gtk4::Fixed::new();
        fixed.set_hexpand(true);
        fixed.set_vexpand(true);
        let picture = gtk4::Picture::new();
        picture.set_content_fit(gtk4::ContentFit::Contain);
        picture.set_can_shrink(true);
        picture.set_hexpand(false);
        picture.set_vexpand(false);
        picture.set_size_request(
            layout.body_size.0.round().max(1.0) as i32,
            layout.body_size.1.round().max(1.0) as i32,
        );
        fixed.put(&picture, 0.0, 0.0);

        // 气泡与工作/说话气泡共用 whisper 变体：字号 f*0.7473、max-width min(f*10.989, size)。
        let (bubble_font_px, _) = pet_font::resolve_font_px(Some(&config.entry.font), config.size);
        let whisper_px = (bubble_font_px * 0.7473).max(1.0);
        let pad_x = bubble_font_px * 0.6593;
        let pad_y = bubble_font_px * 0.4835;
        let radius = bubble_font_px * 0.7692;
        let min_width = bubble_font_px * 2.1978;
        let max_width = (bubble_font_px * 10.989).min(config.size.max(1.0));
        let max_chars = ((max_width / whisper_px).floor() as i32).clamp(14, 24);

        let mut font_desc = gtk4::pango::FontDescription::new();
        font_desc.set_family(&pet_font::font_family_pango(&config.entry.font.family));
        font_desc.set_absolute_size(whisper_px * f64::from(gtk4::pango::SCALE));
        let attrs = gtk4::pango::AttrList::new();
        attrs.insert(gtk4::pango::AttrFontDesc::new(&font_desc));

        // 只过渡正文，气泡外框、进度控件和配图保留原来的对象和点击目标。
        // GtkStack 负责帧时钟、尺寸插值和系统“关闭动画”偏好。
        let bubble_text = gtk4::Stack::new();
        bubble_text.set_can_target(false);
        bubble_text.set_hhomogeneous(false);
        bubble_text.set_vhomogeneous(false);
        bubble_text.set_interpolate_size(true);
        bubble_text.set_transition_duration(180);
        bubble_text.set_transition_type(gtk4::StackTransitionType::SlideUp);
        let bubble_labels = std::array::from_fn(|_| {
            let label = configure_bubble_label(max_chars, &attrs);
            bubble_text.add_child(&label);
            label
        });

        // GtkPicture 的自然尺寸会把高分辨率原图撑到气泡外，按显示尺寸解码。
        let image_px = (whisper_px * pet_font::BUBBLE_METRICS.img_width)
            .clamp(48.0, 120.0)
            .round() as i32;
        let bubble_picture = gtk4::Picture::new();
        bubble_picture.set_content_fit(gtk4::ContentFit::Contain);
        bubble_picture.set_can_shrink(true);
        bubble_picture.set_size_request(image_px, image_px);
        bubble_picture.set_halign(gtk4::Align::Center);
        bubble_picture.set_can_target(false);
        bubble_picture.set_visible(false);

        let bubble_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        bubble_box.add_css_class("dsh-pet-bubble");
        bubble_box.set_halign(gtk4::Align::Center);
        bubble_box.set_valign(gtk4::Align::End);
        bubble_box.set_vexpand(false);
        bubble_box.set_can_target(false);
        bubble_box.append(&bubble_picture);
        bubble_box.append(&bubble_text);

        let bubble_class = format!(
            "dsh-pet-bubble-{}",
            NEXT_BUBBLE_CLASS.fetch_add(1, Ordering::Relaxed)
        );
        bubble_box.add_css_class(&bubble_class);
        let bubble_provider = gtk4::CssProvider::new();
        bubble_provider.load_from_string(&format!(
            ".dsh-pet-bubble.{bubble_class} {{
                border-radius: {radius:.2}px;
                padding: {pad_y:.2}px {pad_x:.2}px;
                min-width: {min_width:.2}px;
            }}"
        ));
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_add_provider_for_display(
                &display,
                &bubble_provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        // 气泡底部小尖角：与气泡背景同色，水平居中贴在气泡底边。它自己不吃指针事件；
        // 气泡能不能点是气泡本体与 Wayland 输入区的事。
        let bubble_tail = create_bubble_tail();
        // `content` 的 spacing 是清单控件与气泡之间的间隙，不能插进气泡和尖角之间；
        // 用零间距的包裹列把气泡本体与尖角紧贴在一起，再整列放进 `content`。
        let bubble_column = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        bubble_column.set_vexpand(false);
        bubble_column.append(&bubble_box);
        bubble_column.append(&bubble_tail);

        let progress_ui = progress::ProgressUi::new();
        let bubble_strip = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        bubble_strip.set_halign(gtk4::Align::Start);
        bubble_strip.set_valign(gtk4::Align::Start);
        // 必须可命中：`can_target(false)` 会让整个子树（含清单按钮）点不动。
        // 真正决定指针能不能进来的是 Wayland 输入区（见 `update_input_region`）。
        bubble_strip.set_can_target(true);
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, progress::PANEL_GAP);
        content.set_vexpand(true);
        content.set_valign(gtk4::Align::End);
        content.append(progress_ui.panel_widget());
        content.append(progress_ui.toggle_widget());
        content.append(&bubble_column);
        bubble_strip.append(&content);
        bubble_strip.set_visible(false);

        let overlay = gtk4::Overlay::new();
        overlay.set_child(Some(&fixed));
        overlay.add_overlay(&bubble_strip);
        window.set_child(Some(&overlay));

        let initial_anim_name = initial_anim.clone();
        let input_region_applied = Rc::new(Cell::new(false));
        // 跨屏拖拽视觉辅助面：与主窗口同源的透明图片层，空输入区、永不接收指针事件。
        // 按住拖动期间主窗口保持原 surface（Wayland 重映射会丢隐式抓取与后续 release），
        // 跨接缝时由 spill 在相邻屏上同步绘制越界部分；平时 `spill_picture` 隐藏。
        let spill_window = gtk4::Window::new();
        spill_window.set_decorated(false);
        spill_window.set_resizable(false);
        spill_window.add_css_class("dsh-pet-window");
        spill_window.init_layer_shell();
        spill_window.set_layer(layer);
        spill_window.set_namespace(Some("bot-glance-pet-spill"));
        spill_window.set_anchor(Edge::Left, true);
        spill_window.set_anchor(Edge::Top, true);
        spill_window.set_keyboard_mode(KeyboardMode::None);
        spill_window.set_exclusive_zone(0);
        spill_window.set_margin(Edge::Left, 0);
        spill_window.set_margin(Edge::Top, 0);
        let spill_fixed = gtk4::Fixed::new();
        let spill_picture = gtk4::Picture::new();
        spill_picture.set_content_fit(gtk4::ContentFit::Contain);
        spill_picture.set_can_shrink(true);
        spill_picture.set_hexpand(false);
        spill_picture.set_vexpand(false);
        spill_picture.set_size_request(
            layout.body_size.0.round().max(1.0) as i32,
            layout.body_size.1.round().max(1.0) as i32,
        );
        spill_picture.set_visible(false);
        spill_fixed.put(&spill_picture, 0.0, 0.0);
        spill_window.set_child(Some(&spill_fixed));
        spill_window.connect_map(|window| {
            let _ = wayland_input::set_input_region_rects(window, &[]);
        });

        let applied_window_size = (
            layout.window_size.0.round().max(1.0) as i32,
            layout.window_size.1.round().max(1.0) as i32,
        );
        let crop_mode = Rc::new(Cell::new(false));
        let initial_body = layout.body_box;
        let meme_catalog = memes::catalog(&roots, &config.asset_root, &config.entry.memes);
        let instance = Self {
            world,
            config,
            roots,
            screen,
            bound_area: Cell::new(bound_area),
            monitor_key: RefCell::new(monitor_key),
            applied_window_size: Cell::new(applied_window_size),
            layer_name,
            window,
            fixed,
            picture,
            spill_window,
            spill_fixed,
            spill_picture,
            spill_presented: Cell::new(false),
            spill_monitor_key: RefCell::new(None),
            bubble_strip,
            progress_ui,
            bubble_box,
            bubble_column,
            bubble_tail,
            bubble_picture,
            bubble_text,
            bubble_labels,
            bubble_provider,
            available_idles,
            anim: RefCell::new(AnimState {
                current_anim: initial_anim_name,
                once: true,
                seq: 0,
                facing: Facing::Left,
                force_once: false,
            }),
            sleep: RefCell::new(SleepMachine::new()),
            flow: RefCell::new(AnimationFlow::new()),
            walk: RefCell::new(WalkDriver::new()),
            motion: MotionState::new(initial_body),
            layout: RefCell::new(layout.clone()),
            player: RefCell::new(PlayerSlot {
                key: Some((initial_anim, true, 0)),
                player: Some(initial_player),
                front_ready_notified: false,
            }),
            work_status: RefCell::new(WorkStatusSnapshot::default()),
            bubble_state: RefCell::new(BubbleState::new()),
            bubble_image_key: RefCell::new(None),
            memes: meme_catalog,
            meme_popup: RefCell::new(None),
            bubble_rect: Cell::new(None),
            progress_rects: RefCell::new(Vec::new()),
            bubble_clickable: Cell::new(false),
            balance_manual: Cell::new(false),
            frozen: Cell::new(false),
            pending_squash: Cell::new(false),
            squash_count: Cell::new(0),
            last_whisper: RefCell::new(None),
            last_about: RefCell::new(None),
            last_transform: RefCell::new(Some((Facing::Left, 0.0, None))),
            menu_popup: RefCell::new(None),
            about_popup: RefCell::new(None),
            rng_state: Cell::new(rng_seed),
            walk_clock: Cell::new(None),
            layout_dirty: Cell::new(false),
            input_region_applied,
            applied_region: RefCell::new(Vec::new()),
            crop_mode,
        };
        instance.set_picture_transform(&layout, Facing::Left, 0.0, None);
        instance.position_bubble_strip(&layout);
        instance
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
        let rect = geometry::hit_rect_i32(&layout.hit_rect);
        let initial = vec![rect];
        if set_input_region_rects(&self.window, &initial) {
            self.input_region_applied.set(true);
            *self.applied_region.borrow_mut() = initial;
            log::info!(
                "pet[{}]: input region limited to the hit box ({}, {}, {}x{})",
                self.config.id,
                rect.0,
                rect.1,
                rect.2,
                rect.3
            );
        } else {
            self.crop_mode.set(true);
            self.bubble_strip.set_visible(false);
            self.set_bubble_visible(false);
            self.bubble_rect.set(None);
            self.bubble_clickable.set(false);
            let (x, y, width, height) = rect;
            self.window.set_default_size(width, height);
            self.window.set_size_request(width, height);
            let left = layout.window_pos.0 + x;
            let top = layout.window_pos.1 + y;
            self.window.set_margin(Edge::Left, left);
            self.window.set_margin(Edge::Top, top);
            self.picture.set_content_fit(gtk4::ContentFit::Contain);
            self.picture.set_size_request(width, height);
            self.fixed.set_child_transform(&self.picture, None);
            log::warn!(
                "pet[{}]: Wayland input region unavailable; cropping the window to the hit box {width}x{height} (bubbles disabled)",
                self.config.id
            );
        }
    }

    /// 把位置偏移（body_offset）和视觉变换（镜像/倾斜/挤压）合成同一个 GtkFixed 子变换。
    ///
    /// GtkFixed 的子变换只有一个槽：`set_child_transform` 会覆盖 `move_` 设的位移，
    /// 之前分开设置导致朝向变化/挤压结束时图片跳回窗口左上角，可见角色和命中区错位。
    fn set_picture_transform(
        &self,
        layout: &PetLayout,
        facing: Facing,
        tilt_deg: f64,
        scale_y: Option<f64>,
    ) {
        let (half, offset) = if self.crop_mode.get() {
            let (_, _, width, height) = geometry::hit_rect_i32(&layout.hit_rect);
            (
                (f64::from(width) / 2.0, f64::from(height) / 2.0),
                (0.0, 0.0),
            )
        } else {
            (
                (layout.body_size.0 / 2.0, layout.body_size.1 / 2.0),
                layout.body_offset,
            )
        };
        let transform = pet_picture_matrix(facing, tilt_deg, scale_y, half, offset);
        self.fixed
            .set_child_transform(&self.picture, Some(&transform));
    }

    fn refresh_picture_transform(&self, layout: &PetLayout) {
        let facing = self.anim.borrow().facing;
        let tilt_deg = self.motion.tilt.borrow().deg();
        let scale_y = self.motion.squash.borrow().active_scale_y(Instant::now());
        self.set_picture_transform(layout, facing, tilt_deg, scale_y);
    }

    fn viewport(&self) -> (f64, f64) {
        let area = self.bound_area.get();
        (area.width, area.height)
    }

    fn current_walk_space(&self) -> gd::WalkAreaSpace {
        self.world
            .upgrade()
            .map(|world| world.walk_space.borrow().clone())
            .unwrap_or_else(|| walk_space_for(&[self.bound_area.get()]))
    }

    fn metrics(&self) -> PetMetrics {
        geometry::derive_pet_metrics(self.config.size)
    }

    fn with_flow_port<T>(&self, f: impl FnOnce(&mut PetPort<'_>) -> T) -> T {
        self.with_flow_port_at(Instant::now(), f)
    }

    fn with_flow_port_at<T>(&self, now: Instant, f: impl FnOnce(&mut PetPort<'_>) -> T) -> T {
        let mut anim = self.anim.borrow_mut();
        let mut walk = self.walk.borrow_mut();
        let body_box = self.motion.box_pos.get();
        let work_status = self.work_status.borrow().clone();
        let is_flying = self.motion.flight.borrow().is_flying();
        let mut port = PetPort {
            id: &self.config.id,
            entry: &self.config.entry,
            memes: &self.memes,
            metrics: self.metrics(),
            walk_space: self.current_walk_space(),
            fixed_enabled: self.config.fixed_enabled,
            frozen: self.frozen.get(),
            work_status_enabled: self.config.work_status_enabled,
            work_status,
            anim: &mut anim,
            sleep: &self.sleep,
            walk: &mut walk,
            box_pos: body_box,
            is_flying,
            pending_squash: &self.pending_squash,
            rng_state: &self.rng_state,
            last_whisper: &self.last_whisper,
            bubble: &self.bubble_state,
            now,
        };
        f(&mut port)
    }

    /// 窗口绑定在所属显示器上，局部坐标加上显示器全局原点即全局指针坐标；裁剪模式下窗口 margin 即局部命中框偏移。
    fn pointer_global(&self, local: (f64, f64)) -> (f64, f64) {
        let area = self.bound_area.get();
        if self.crop_mode.get() {
            let layout = self.layout.borrow();
            return (
                area.x + f64::from(layout.hit_rect.x.round() as i32) + local.0,
                area.y + f64::from(layout.hit_rect.y.round() as i32) + local.1,
            );
        }
        (area.x + local.0, area.y + local.1)
    }

    fn on_before_paint(&self, _clock: &gtk4::gdk::FrameClock) {
        // 只由主实例的帧时钟驱动全局物理步进，避免多窗口中一帧被推进多次。
        if let Some(world) = self.world.upgrade() {
            let is_primary = world
                .instances
                .borrow()
                .first()
                .is_some_and(|first| std::ptr::eq(first.as_ref(), self));
            if is_primary {
                world.step_motion_now(Instant::now());
            }
        }
        // 布局（图片偏移、输入区）每帧最多落地一次。
        if self.layout_dirty.replace(false) {
            let layout = self.layout.borrow().clone();
            self.apply_layout_to_window(&layout);
        }
    }

    fn current_visual_key(&self, now: Instant) -> (Facing, f64, Option<f64>) {
        (
            self.anim.borrow().facing,
            self.motion.tilt.borrow().deg(),
            self.motion.squash.borrow().active_scale_y(now),
        )
    }

    fn has_active_motion(&self, now: Instant) -> bool {
        self.motion.drag.borrow().is_dragging()
            || self.motion.flight.borrow().is_flying()
            || self.motion.squash.borrow().is_active(now)
            || self.motion.tilt.borrow().is_recovering()
            || self.motion.position_follow.borrow().is_active()
            || self.last_transform.borrow().as_ref() != Some(&self.current_visual_key(now))
    }

    fn apply_layout_to_window(&self, layout: &PetLayout) {
        if self.crop_mode.get() {
            let (x, y, width, height) = geometry::hit_rect_i32(&layout.hit_rect);
            self.window.set_default_size(width, height);
            self.window.set_size_request(width, height);
            self.window.set_margin(Edge::Left, x);
            self.window.set_margin(Edge::Top, y);
            self.picture.set_content_fit(gtk4::ContentFit::Contain);
            self.picture.set_size_request(width, height);
        } else {
            let ww = layout.window_size.0.round().max(1.0) as i32;
            let wh = layout.window_size.1.round().max(1.0) as i32;
            if self.applied_window_size.get() != (ww, wh) {
                self.window.set_default_size(ww, wh);
                self.window.set_size_request(ww, wh);
                self.applied_window_size.set((ww, wh));
            }
            self.position_bubble_strip(layout);
            self.update_bubble_rect();
        }
        self.refresh_picture_transform(layout);
        self.update_input_region();
        self.sync_spill();
        self.window.queue_draw();
    }

    fn position_bubble_strip(&self, layout: &PetLayout) {
        let strip_w = layout.body_size.0.round().max(1.0) as i32;
        let strip_bottom = bubble_strip_bottom(layout);
        self.bubble_strip.set_size_request(strip_w, strip_bottom);
        self.bubble_strip
            .set_margin_start(layout.body_offset.0.round() as i32);
        self.bubble_strip.set_margin_top(0);
    }

    fn compute_layout(&self, body_global: (f64, f64)) -> PetLayout {
        let areas = self
            .world
            .upgrade()
            .map(|world| world.monitor_rects.borrow().clone())
            .unwrap_or_else(|| vec![self.bound_area.get()]);
        layout_for_bound_area(self.config.size, body_global, self.bound_area.get(), &areas)
    }

    fn set_body_box(&self, body_x: f64, body_y: f64) {
        let new_layout = self.compute_layout((body_x, body_y));
        self.motion.box_pos.set(new_layout.body_box);
        let old = self.layout.borrow().clone();
        if old == new_layout {
            return;
        }
        *self.layout.borrow_mut() = new_layout;
        self.layout_dirty.set(true);
        self.window.queue_draw();
    }

    /// 绑定窗口到第 `index` 块显示器并更新显示器原点/局部区域缓存；只在跨屏或热插拔时调用。
    fn bind_monitor_index(&self, index: usize) {
        let info = self
            .world
            .upgrade()
            .and_then(|world| world.monitors.borrow().get(index).cloned());
        if let Some(info) = info {
            displays::bind_window_monitor(&self.window, Some(&info.monitor));
            if !self.crop_mode.get() {
                self.window.set_margin(Edge::Left, 0);
                self.window.set_margin(Edge::Top, 0);
            }
            self.bound_area.set(info.area());
            *self.monitor_key.borrow_mut() = Some(info.key);
        } else {
            self.bound_area.set(Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(self.screen.0),
                height: f64::from(self.screen.1),
            });
            *self.monitor_key.borrow_mut() = None;
        }
    }

    /// 当身体中心所在显示器改变时切换主窗口 monitor（仅切换一次，绝不每帧 set_monitor）。
    /// 拖拽按住期间不切主窗口 monitor（保住隐式抓取与后续 motion/release），改由 spill 窗口投影跨屏部分。
    fn sync_monitor_for_body(&self, allow_main_switch: bool) {
        let target = self.world.upgrade().and_then(|world| {
            let index = gd::monitor_index_for_body(
                &world.monitor_rects.borrow(),
                self.motion.box_pos.get(),
                self.config.size,
            )?;
            let key = world
                .monitors
                .borrow()
                .get(index)
                .map(|info| info.key.clone());
            Some((index, key))
        });
        let Some((index, target_key)) = target else {
            self.sync_spill();
            return;
        };
        let need_rebind = target_key != *self.monitor_key.borrow();
        let allow = allow_main_switch && !self.motion.drag.borrow().is_active();
        if need_rebind && allow {
            self.bind_monitor_index(index);
            let new_layout = self.compute_layout(self.motion.box_pos.get());
            *self.layout.borrow_mut() = new_layout.clone();
            self.motion.box_pos.set(new_layout.body_box);
            self.layout_dirty.set(false);
            self.apply_layout_to_window(&new_layout);
            return;
        }
        self.sync_spill();
    }

    /// 跨接缝拖拽/抛掷时，若身体超出当前绑定显示器并与另一块显示器重叠，
    /// 在重叠的另一块显示器上用辅助窗口投影同一纹理与变换（空输入区，不抢输入）。
    fn sync_spill(&self) {
        if self.crop_mode.get() {
            if self.spill_picture.is_visible() {
                self.spill_picture.set_visible(false);
            }
            return;
        }
        let layout = self.layout.borrow().clone();
        let best = {
            let Some(world) = self.world.upgrade() else {
                return;
            };
            let infos = world.monitors.borrow();
            let bound_key = self.monitor_key.borrow().clone();
            let (bx, by) = layout.body_box;
            let mut best: Option<(usize, f64)> = None;
            for (index, info) in infos.iter().enumerate() {
                if bound_key.as_deref() == Some(info.key.as_str()) {
                    continue;
                }
                let area = info.area();
                let ix = (bx + layout.body_size.0).min(area.x + area.width) - bx.max(area.x);
                let iy = (by + layout.body_size.1).min(area.y + area.height) - by.max(area.y);
                if ix > 0.0 && iy > 0.0 {
                    let overlap = ix * iy;
                    if best.is_none_or(|(_, prev)| overlap > prev) {
                        best = Some((index, overlap));
                    }
                }
            }
            best.map(|(index, _)| infos[index].clone())
        };
        let Some(info) = best else {
            if self.spill_picture.is_visible() {
                self.spill_picture.set_visible(false);
            }
            return;
        };
        let area = info.area();
        if self.spill_monitor_key.borrow().as_deref() != Some(info.key.as_str()) {
            displays::bind_window_monitor(&self.spill_window, Some(&info.monitor));
            let (w, h) = (
                area.width.round().max(1.0) as i32,
                area.height.round().max(1.0) as i32,
            );
            self.spill_window.set_default_size(w, h);
            self.spill_window.set_size_request(w, h);
            self.spill_window.set_margin(Edge::Left, 0);
            self.spill_window.set_margin(Edge::Top, 0);
            *self.spill_monitor_key.borrow_mut() = Some(info.key);
        }
        let offset = (layout.body_box.0 - area.x, layout.body_box.1 - area.y);
        let half = (layout.body_size.0 / 2.0, layout.body_size.1 / 2.0);
        let facing = self.anim.borrow().facing;
        let tilt = self.motion.tilt.borrow().deg();
        let scale_y = self.motion.squash.borrow().active_scale_y(Instant::now());
        let transform = pet_picture_matrix(facing, tilt, scale_y, half, offset);
        self.spill_fixed
            .set_child_transform(&self.spill_picture, Some(&transform));
        if self.spill_picture.paintable() != self.picture.paintable() {
            self.spill_picture
                .set_paintable(self.picture.paintable().as_ref());
        }
        if !self.spill_presented.get() {
            self.spill_window.present();
            self.spill_presented.set(true);
        }
        if !self.spill_picture.is_visible() {
            self.spill_picture.set_visible(true);
        }
    }

    fn bubble_slot_input(&self) -> BubbleSlotInput {
        let balance_available = self
            .world
            .upgrade()
            .is_some_and(|world| world.balance_enabled.get());
        BubbleSlotInput {
            work_status_enabled: self.config.work_status_enabled,
            balance_available,
            balance_enabled: self.config.balance_enabled,
            balance_manual: self.balance_manual.get(),
            ..Default::default()
        }
    }

    /// 此刻该展示的清单：只在忙档位（思考/工作/阶段完成）且有当前会话清单时给出。
    ///
    /// 等待/出错/完成档位与没有清单的情况都返回 `None`，气泡照旧显示台词或工具摘要。
    fn active_progress(&self) -> Option<bot_glance_backend_api::progress::ProgressList> {
        if !self.config.work_status_enabled {
            return None;
        }
        let snapshot = self.work_status.borrow();
        if !progress::summary_state(snapshot.state) {
            return None;
        }
        snapshot.progress.clone().filter(|list| !list.is_empty())
    }

    fn bubble_view(&self) -> (BubbleSlot, Option<String>, Option<String>, bool) {
        let input = self.bubble_slot_input();
        let bubble = self.bubble_state.borrow();
        let slot = bubble.decide(&input);
        let text = match slot {
            BubbleSlot::Work | BubbleSlot::WorkTerminal => self
                .active_progress()
                .map(|list| progress::summary_text(&list))
                .or_else(|| bubble.work_text().map(str::to_owned)),
            BubbleSlot::Whisper => bubble.whisper_text().map(str::to_owned),
            BubbleSlot::Balance => bubble.balance_text().map(str::to_owned),
            _ => None,
        };
        // 配图只是点缀：缺图时调用方仍然按文字显示气泡。
        let image = match slot {
            BubbleSlot::Work | BubbleSlot::WorkTerminal => bubble.work_image().map(str::to_owned),
            BubbleSlot::Whisper => bubble.whisper_image().map(str::to_owned),
            _ => None,
        };
        let clickable = match slot {
            BubbleSlot::Work | BubbleSlot::WorkTerminal => {
                let session_id = self.work_status.borrow().session_id.clone();
                bubble.click_target(session_id.as_deref(), true).is_some()
            }
            BubbleSlot::Whisper => {
                bubble.whisper_on() && bubble.whisper_text().is_some_and(|text| !text.is_empty())
            }
            _ => false,
        };
        (slot, text, image, clickable)
    }

    /// 按当前气泡槽位切换配图：只在图片名变化时读盘解码，无图或图缺失时隐藏图片但保留文字。
    fn sync_bubble_image(&self, image: Option<&str>) {
        let key = image.map(str::to_owned);
        if *self.bubble_image_key.borrow() == key {
            return;
        }
        let texture = image
            .and_then(|name| memes::meme_path(&self.roots, &self.config.asset_root, name))
            .and_then(|path| {
                match gtk4::gdk_pixbuf::Pixbuf::from_file_at_scale(
                    &path,
                    self.bubble_picture.width_request(),
                    self.bubble_picture.height_request(),
                    true,
                ) {
                    Ok(pixels) => Some(meme_texture(&pixels)),
                    Err(error) => {
                        log::debug!(
                            "pet[{}]: cannot load bubble image {:?}: {error}",
                            self.config.id,
                            path.display().to_string()
                        );
                        None
                    }
                }
            });
        match texture {
            Some(texture) => {
                self.bubble_picture.set_paintable(Some(&texture));
                self.bubble_picture.set_visible(true);
            }
            None => {
                self.bubble_picture
                    .set_paintable(None::<&gtk4::gdk::Texture>);
                self.bubble_picture.set_visible(false);
            }
        }
        *self.bubble_image_key.borrow_mut() = key;
    }

    /// 气泡本体与底部小尖角一起显隐：任何地方都走这里，别单独动 `bubble_box`，
    /// 否则只有清单控件（或什么都不显示）时会出现一个没有气泡的孤立尖角。
    fn set_bubble_visible(&self, visible: bool) {
        self.bubble_box.set_visible(visible);
        self.bubble_tail.set_visible(visible);
    }

    fn sync_bubble_ui(&self, _now: Instant) {
        if self.crop_mode.get() {
            if self.bubble_box.is_visible() || self.bubble_strip.is_visible() {
                self.set_bubble_visible(false);
                self.bubble_strip.set_visible(false);
            }
            self.sync_bubble_image(None);
            self.bubble_box.set_can_target(false);
            self.bubble_clickable.set(false);
            self.bubble_rect.set(None);
            self.sync_progress_ui(false);
            self.update_input_region();
            return;
        }
        let (slot, text, image, clickable) = self.bubble_view();
        let displayable = !matches!(slot, BubbleSlot::None)
            && text.as_deref().is_some_and(|text| !text.is_empty());
        if displayable {
            let text = text.unwrap_or_default();
            let [a, b] = &self.bubble_labels;
            let (current, next) =
                if self.bubble_text.visible_child().as_ref() == Some(a.upcast_ref()) {
                    (a, b)
                } else {
                    (b, a)
                };
            if current.text().as_str() != text {
                let label = if self.bubble_text.is_mapped() {
                    next
                } else {
                    current
                };
                label.set_text(&text);
                // 能在一行内排完的台词不要在窄框展开时反复换行。
                let layout = label.create_pango_layout(Some(&text));
                layout.set_attributes(label.attributes().as_ref());
                label.set_wrap(true);
                let width = label.measure(gtk4::Orientation::Horizontal, -1).1;
                let available = self.bubble_strip.width_request().saturating_sub(48);
                label.set_wrap(layout.pixel_size().0 > width.min(available));
                self.bubble_text.set_visible_child(label);
            }
            self.sync_bubble_image(image.as_deref());
            self.bubble_box.set_can_target(clickable);
            self.set_bubble_visible(true);
            self.bubble_strip.set_visible(true);
            self.bubble_clickable.set(clickable);
            self.sync_progress_ui(true);
            self.update_bubble_rect();
        } else {
            if self.bubble_box.is_visible() || self.bubble_strip.is_visible() {
                self.set_bubble_visible(false);
                self.bubble_strip.set_visible(false);
            }
            self.sync_bubble_image(None);
            self.bubble_box.set_can_target(false);
            self.bubble_clickable.set(false);
            self.bubble_rect.set(None);
            self.sync_progress_ui(false);
        }
        self.update_input_region();
    }

    /// 同步气泡旁的清单控件：没有清单、档位不对或气泡不可见时全部收起。
    fn sync_progress_ui(&self, bubble_displayable: bool) {
        let list = if bubble_displayable && !self.crop_mode.get() {
            self.active_progress()
        } else {
            None
        };
        let available = if list.is_some() {
            let layout = self.layout.borrow().clone();
            // 气泡列 = 气泡本体 + 底部小尖角：面板要让开整列，别压到尖角上。
            let bubble_height = self
                .bubble_column
                .measure(gtk4::Orientation::Vertical, -1)
                .1;
            bubble_strip_bottom(&layout) - bubble_height - progress::PANEL_GAP
        } else {
            0
        };
        let max_height =
            progress::panel_max_height(available, self.bound_area.get().height.round() as i32);
        self.progress_ui.sync(list.as_ref(), max_height);
    }

    /// 进度按钮与展开面板当前占用的命中矩形（左、上、宽、高）。
    fn progress_hit_rects(&self) -> Vec<(i32, i32, i32, i32)> {
        let layout = self.layout.borrow().clone();
        let max_w = layout.window_size.0.round().max(1.0) as i32;
        let max_h = layout.window_size.1.round().max(1.0) as i32;
        let mut rects = Vec::new();
        let widgets = [
            self.progress_ui
                .toggle_widget()
                .upcast_ref::<gtk4::Widget>(),
            self.progress_ui.panel_widget().upcast_ref::<gtk4::Widget>(),
        ];
        for widget in widgets {
            if !widget.is_visible() {
                continue;
            }
            let Some(rect) = widget.compute_bounds(&self.window) else {
                continue;
            };
            let x0 = (rect.x().round() as i32).clamp(0, max_w);
            let y0 = (rect.y().round() as i32).clamp(0, max_h);
            let x1 = ((rect.x() + rect.width()).round() as i32).clamp(0, max_w);
            let y1 = ((rect.y() + rect.height()).round() as i32).clamp(0, max_h);
            if x1 > x0 && y1 > y0 {
                rects.push((x0, y0, x1 - x0, y1 - y0));
            }
        }
        rects
    }

    fn update_bubble_rect(&self) {
        if self.crop_mode.get() || !self.bubble_box.is_visible() {
            self.bubble_rect.set(None);
            self.progress_rects.borrow_mut().clear();
            return;
        }
        let layout = self.layout.borrow().clone();
        let max_w = layout.window_size.0.round().max(1.0) as i32;
        let max_h = layout.window_size.1.round().max(1.0) as i32;
        let Some(rect) = self.bubble_box.compute_bounds(&self.window) else {
            self.bubble_rect.set(None);
            return;
        };
        let x0 = (rect.x().round() as i32).clamp(0, max_w);
        let y0 = (rect.y().round() as i32).clamp(0, max_h);
        let x1 = ((rect.x() + rect.width()).round() as i32).clamp(0, max_w);
        let y1 = ((rect.y() + rect.height()).round() as i32).clamp(0, max_h);
        let width = x1 - x0;
        let height = y1 - y0;
        if width > 0 && height > 0 {
            self.bubble_rect.set(Some((x0, y0, width, height)));
        } else {
            self.bubble_rect.set(None);
        }
        *self.progress_rects.borrow_mut() = self.progress_hit_rects();
    }

    fn update_input_region(&self) {
        if self.crop_mode.get() || !self.input_region_applied.get() {
            return;
        }
        let layout = self.layout.borrow().clone();
        let mut rects = vec![geometry::hit_rect_i32(&layout.hit_rect)];
        if self.bubble_clickable.get() {
            if let Some(rect) = self.bubble_rect.get() {
                if rect.2 > 0 && rect.3 > 0 {
                    rects.push(rect);
                }
            }
        }
        // 清单按钮与展开面板各自占一块命中区：列表吃自己的点击，不穿给桌宠也不漏给桌面。
        rects.extend(self.progress_rects.borrow().iter().copied());
        if *self.applied_region.borrow() == rects {
            return;
        }
        if set_input_region_rects(&self.window, &rects) {
            *self.applied_region.borrow_mut() = rects;
        } else {
            log::warn!(
                "pet[{}]: failed to update the Wayland input region",
                self.config.id
            );
        }
    }

    fn tick_bubble(&self, now: Instant) {
        let _events = self.bubble_state.borrow_mut().tick(now);
        self.sync_bubble_ui(now);
    }

    fn consume_work_status(&self, snapshot: &WorkStatusSnapshot, tick: u64, now: Instant) {
        *self.work_status.borrow_mut() = snapshot.clone();
        self.with_flow_port_at(now, |port| {
            let mut flow = self.flow.borrow_mut();
            let mut rng = || next_random(&self.rng_state);
            flow.consume_work_status(port, snapshot, tick, &mut rng);
        });
        self.sync_bubble_ui(now);
    }

    fn click_bubble_at(&self, now: Instant) -> bool {
        let input = self.bubble_slot_input();
        let (slot, target) = {
            let bubble = self.bubble_state.borrow();
            let slot = bubble.decide(&input);
            let target = if matches!(slot, BubbleSlot::Work | BubbleSlot::WorkTerminal) {
                let session_id = self.work_status.borrow().session_id.clone();
                bubble.click_target(session_id.as_deref(), true)
            } else {
                None
            };
            (slot, target)
        };
        match slot {
            BubbleSlot::Work | BubbleSlot::WorkTerminal => {
                let Some(session_id) = target else {
                    return false;
                };
                log::info!(
                    "pet[{}]: work bubble click opens session {session_id}",
                    self.config.id
                );
                if let Some(world) = self.world.upgrade() {
                    let target = world
                        .shown_work_target
                        .borrow()
                        .clone()
                        .unwrap_or_else(|| work_bubble_target(BackendId::Dsh, session_id));
                    (world.actions.open_backend_window)(target);
                }
                true
            }
            BubbleSlot::Whisper => {
                log::info!("pet[{}]: whisper bubble popped", self.config.id);
                self.bubble_state.borrow_mut().clear_whisper();
                self.sync_bubble_ui(now);
                true
            }
            _ => false,
        }
    }

    fn on_bubble_click_at(&self, now: Instant) {
        let _ = self.click_bubble_at(now);
    }

    fn say(&self, say: &LocalSay) {
        let now = Instant::now();
        self.with_flow_port_at(now, |port| {
            let mut flow = self.flow.borrow_mut();
            let mut rng = || next_random(&self.rng_state);
            flow.speak(
                &say.text,
                say.image.as_deref(),
                say.url.as_deref(),
                say.duration,
                say.anim,
                port,
                &mut rng,
            );
        });
        self.sync_bubble_ui(now);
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
        let (desired_anim, desired_once, desired_seq, force_once) = {
            let anim = self.anim.borrow();
            (
                anim.current_anim.clone(),
                anim.once,
                anim.seq,
                anim.force_once,
            )
        };
        let (needs_load, previous_key) = {
            let slot = self.player.borrow();
            (
                slot.key.as_ref() != Some(&(desired_anim.clone(), desired_once, desired_seq)),
                slot.key.clone(),
            )
        };
        if !needs_load {
            if force_once {
                if let Some(player) = self.player.borrow().player.as_ref() {
                    player.set_end_mode(EndMode::Once);
                }
            }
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
        let end_mode = if desired_once || force_once {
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
            self.start_squash(now, SQ_SQUASH);
        }
        self.motion.tilt.borrow_mut().refresh();
        self.apply_visual_transform(now);
        let has_pending = self.walk.borrow().has_pending();
        if !has_pending {
            return;
        }
        let layout = self.layout.borrow().clone();
        let metrics = self.metrics();
        let center_global = (
            layout.body_box.0 + metrics.half_w,
            layout.body_box.1 + metrics.half_h,
        );
        let space = self.current_walk_space();
        let center = space.local_center(center_global);
        let facing = self.anim.borrow().facing;
        let mut played: Option<String> = None;
        let mut committed: Option<WalkCommit> = None;
        {
            let mut walk = self.walk.borrow_mut();
            let mut ctx = WalkCtx {
                metrics,
                viewport: space.size,
                center,
                facing,
                moves: &self.config.entry.animations.moves,
                is_flying: false,
                areas: Some(space.local_areas.clone()),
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
        let work_state = self.work_status.borrow().state;
        // 上游：isDragging() || frozen 时 ended 记 ignore，但 ignore 仍进入 apply_ended_cue
        // （先消费 sleep.consumeEnded 再提前返回）；拖拽/按压中不换源。
        let ignored = ignore_ended_cue(self.frozen.get(), self.motion.drag.borrow().is_active());
        let cue = if ignored {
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
        let center_global = (
            layout.body_box.0 + metrics.half_w,
            layout.body_box.1 + metrics.half_h,
        );
        let space = self.current_walk_space();
        let center = space.local_center(center_global);
        let facing = self.anim.borrow().facing;
        let mut played: Option<String> = None;
        let mut committed: Option<WalkCommit> = None;
        let (result, ratios) = {
            let mut walk = self.walk.borrow_mut();
            let mut ctx = WalkCtx {
                metrics,
                viewport: space.size,
                center,
                facing,
                moves: &self.config.entry.animations.moves,
                is_flying: false,
                areas: Some(space.local_areas.clone()),
                on_play: &mut |name: &str| played = Some(name.to_owned()),
                on_commit: &mut |commit: WalkCommit| committed = Some(commit),
            };
            let result = walk.step(position, &mut ctx);
            let ratios = walk.current_ratio();
            (result, ratios)
        };
        let _ = played;
        if let Some((rx, ry)) = ratios {
            let (body_x, body_y) = space.body_from_ratio(rx, ry, (metrics.half_w, metrics.half_h));
            self.set_body_box(body_x, body_y);
            self.sync_monitor_for_body(true);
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

    fn start_squash(&self, now: Instant, depth: f64) {
        self.squash_count.set(self.squash_count.get() + 1);
        log::info!("pet[{}]: squash start", self.config.id);
        let animations_enabled =
            gtk4::Settings::default().is_none_or(|settings| settings.is_gtk_enable_animations());
        if animations_enabled {
            self.motion.squash.borrow_mut().start(now, depth);
        } else {
            self.motion.squash.borrow_mut().stop();
        }
        self.apply_visual_transform(now);
    }

    fn apply_visual_transform(&self, now: Instant) {
        let facing = self.anim.borrow().facing;
        let tilt_deg = self.motion.tilt.borrow().deg();
        let scale_y = self.motion.squash.borrow().active_scale_y(now);
        let key = (facing, tilt_deg, scale_y);
        if *self.last_transform.borrow() == Some(key) {
            return;
        }
        *self.last_transform.borrow_mut() = Some(key);
        let layout = self.layout.borrow().clone();
        self.set_picture_transform(&layout, facing, tilt_deg, scale_y);
    }

    fn step_visual(&self, now: Instant, dt: f64) {
        self.motion.tilt.borrow_mut().ease(dt);
        {
            let mut squash = self.motion.squash.borrow_mut();
            if squash.start.is_some() && !squash.is_active(now) {
                squash.stop();
            }
        }
        self.apply_visual_transform(now);
    }

    fn tick_frames(&self, now: Instant) {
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
        self.tick_bubble(now);
    }

    fn with_motion_ctx_at<T>(&self, now: Instant, f: impl FnOnce(&mut MotionCtx<'_>) -> T) -> T {
        let sleeping = self.sleep.borrow().sleeping();
        let anims = &self.config.entry.animations;
        let physics = &self.config.entry.physics;
        let pools = flow::motion_pools(anims, physics.impact_anim_enabled, sleeping);
        let current_anim = self.anim.borrow().current_anim.clone();
        let facing = self.anim.borrow().facing;
        let box_pos = self.motion.box_pos.get();
        let metrics = self.metrics();
        let viewport = self.viewport();
        let mut rng = || next_random(&self.rng_state);
        let mut grab_velocity = || {
            let flight = self.motion.flight.borrow();
            if flight.is_flying() {
                Some(flight.velocity())
            } else {
                None
            }
        };
        let mut on_wake = || {
            self.request_wake();
        };
        let mut resume_work = || {
            self.with_flow_port(|port| {
                let mut flow = self.flow.borrow_mut();
                let mut rng = || next_random(&self.rng_state);
                flow.resume_work_status_anim(port, &mut rng)
            })
        };
        let mut stop_flight = || {
            self.stop_flight_at(now);
        };
        let mut stop_autonomy = || {
            self.stop_autonomy();
        };
        // 落位和抛掷可能重新绑定显示器。等待拖拽控制器释放可变借用再操作窗口。
        let mut flight = None;
        let mut start_flight = |pos, velocity| flight = Some((pos, velocity));
        let mut play_once = |name: &str| {
            self.play_once_anim(name);
        };
        let mut mark_squash = || {
            self.pending_squash.set(true);
        };
        let mut bump_seq = || {
            let mut anim = self.anim.borrow_mut();
            anim.seq = anim.seq.wrapping_add(1);
        };
        let mut placement = None;
        let mut on_place = |point| placement = Some(point);
        let mut on_click_sound = || {
            self.play_click_sound();
        };
        let mut on_set_once = |value: bool| {
            self.anim.borrow_mut().once = value;
        };
        let mut on_unfreeze = || {
            self.unfreeze_local();
        };
        let mut ctx = MotionCtx {
            size: self.config.size,
            metrics,
            viewport,
            box_pos,
            facing,
            physics,
            drag_anims: pools.drag,
            click_anims: pools.click,
            impact_anims: &anims.impacts,
            idle_anims: pools.idle,
            impact_enabled: pools.impact_enabled,
            sleeping,
            frozen: self.frozen.get(),
            current_anim: &current_anim,
            rng: &mut rng,
            grab_velocity: &mut grab_velocity,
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
        let result = f(&mut ctx);
        if let Some(point) = placement {
            self.place_at(point);
        }
        if let Some(((x, y), (vx, vy))) = flight {
            self.start_flight_at(x, y, vx, vy, now);
        }
        result
    }

    fn stop_autonomy(&self) {
        self.walk.borrow_mut().stop();
        self.walk_clock.set(None);
        self.motion.position_follow.borrow_mut().stop();
    }

    fn stop_flight_at(&self, now: Instant) {
        let speed = self.motion.flight.borrow_mut().stop();
        self.motion.velocity.set((0.0, 0.0));
        self.motion.tilt.borrow_mut().rest_at(now);
        if let Some(speed) = speed {
            log::debug!(
                "pet[{}]: flight stopped at speed {speed:.0}",
                self.config.id
            );
        }
    }

    fn start_flight_at(&self, x: f64, y: f64, vx: f64, vy: f64, now: Instant) {
        self.stop_autonomy();
        let metrics = self.metrics();
        let areas = self
            .world
            .upgrade()
            .map(|world| world.monitor_rects.borrow().clone())
            .unwrap_or_else(|| vec![self.bound_area.get()]);
        let space = physics::throw_space(&areas, None, self.config.size, metrics.side_allow);
        self.set_body_box(x, y);
        self.sync_monitor_for_body(true);
        let (sx, sy) = self.motion.box_pos.get();
        self.motion.flight.borrow_mut().start_in_space(
            sx,
            sy,
            vx,
            vy,
            &space,
            &self.config.entry.physics,
        );
        self.motion.velocity.set((vx, vy));
        if let Some(world) = self.world.upgrade() {
            world.last_motion.set(Some(now));
        }
        log::info!(
            "pet[{}]: flight start at ({sx:.1}, {sy:.1}) v=({vx:.0}, {vy:.0})",
            self.config.id
        );
    }

    fn play_once_anim(&self, name: &str) {
        let mut anim = self.anim.borrow_mut();
        anim.once = true;
        anim.current_anim = name.to_owned();
        log::debug!("pet[{}]: play once {name:?}", self.config.id);
    }

    /// 驱动协议点播：`once=false` 时把这段动画当作新的常驻动画。
    fn play_anim_named(&self, name: &str, once: bool) {
        let mut anim = self.anim.borrow_mut();
        anim.once = once;
        anim.current_anim = name.to_owned();
        log::debug!(
            "pet[{}]: driver play {name:?} (once={once})",
            self.config.id
        );
    }

    /// 驱动协议 `state` 快照：本实例此刻的可见事实。
    fn driver_facts(&self) -> PetDriverFacts {
        let (bubble_text, bubble_image, work_bubble) = {
            let bubble = self.bubble_state.borrow();
            let (text, image) = bubble.whisper_content();
            let summary = self.active_progress().as_ref().map(progress::summary_text);
            (text, image, summary.or_else(|| bubble.work_content()))
        };
        PetDriverFacts {
            id: self.config.id.clone(),
            sleeping: self.sleep.borrow().sleeping(),
            position: self.layout.borrow().body_box,
            animation: Some(self.anim.borrow().current_anim.clone()),
            bubble_text,
            bubble_image,
            work_bubble,
        }
    }

    /// 素材包里是否存在这段动画（驱动协议点播前置校验）。
    fn has_animation(&self, name: &str) -> bool {
        assets::resolve_animation_path(&self.roots, &self.config.asset_root, name).is_some()
    }

    fn play_click_sound(&self) {
        crate::pet::player::play_click_sound(self.config.entry.click_sound_enabled, &self.roots);
    }

    fn balance_blocked(&self) -> bool {
        let sleeping = self.sleep.borrow().sleeping();
        let bubble = self.bubble_state.borrow();
        !balance::display_allowed(balance::DisplayGate {
            sleeping,
            work_on: bubble.work_on(),
            work_terminal: bubble.work_terminal(),
            work_text_present: bubble.work_text().is_some_and(|text| !text.is_empty()),
            work_status_enabled: self.config.work_status_enabled,
        })
    }

    fn start_manual_balance_query(self: &Rc<Self>) {
        if self.balance_blocked() {
            log::debug!(
                "pet[{}]: balance query skipped by sleep/terminal gate",
                self.config.id
            );
            return;
        }
        let Some(world) = self.world.upgrade() else {
            return;
        };
        world.request_balance_query(true, Instant::now());
    }

    fn show_balance_reading(
        &self,
        reading: &BalanceReading,
        text: &str,
        manual: bool,
        now: Instant,
    ) -> bool {
        if self.balance_blocked() {
            log::debug!(
                "pet[{}]: balance bubble suppressed by sleep/terminal gate",
                self.config.id
            );
            return false;
        }
        self.balance_manual.set(manual);
        self.bubble_state.borrow_mut().show_balance(text, now);
        if let Some(name) =
            balance::balance_animation(&self.config.entry.animations, reading.tier())
        {
            self.stop_autonomy();
            self.play_balance_anim(&name);
        }
        self.sync_bubble_ui(now);
        log::debug!(
            "pet[{}]: balance bubble shown (remaining={:.1}, tier={})",
            self.config.id,
            reading.remaining,
            reading.tier()
        );
        true
    }

    fn play_balance_anim(&self, name: &str) {
        let mut anim = self.anim.borrow_mut();
        anim.once = true;
        anim.current_anim = name.to_owned();
        anim.force_once = false;
        anim.seq = anim.seq.wrapping_add(1);
        log::debug!("pet[{}]: balance animation {name:?}", self.config.id);
    }

    fn unfreeze_local(&self) {
        if self.frozen.replace(false) {
            log::info!("pet[{}]: unfrozen by pointer press", self.config.id);
            let now = Instant::now();
            self.with_flow_port_at(now, |port| {
                let mut flow = self.flow.borrow_mut();
                let mut rng = || next_random(&self.rng_state);
                flow.on_resume(port, &mut rng);
            });
            self.sync_bubble_ui(now);
        }
    }

    fn place_at(&self, point: (f64, f64)) {
        let areas = self
            .world
            .upgrade()
            .map(|world| world.monitor_rects.borrow().clone())
            .unwrap_or_else(|| vec![self.bound_area.get()]);
        let clamped = gd::clamp_body_to_regions(&areas, point, self.config.size);
        self.set_body_box(clamped.0, clamped.1);
        self.sync_monitor_for_body(true);
        let body = self.layout.borrow().body_box;
        log::debug!(
            "pet[{}]: drag place at ({:.1}, {:.1})",
            self.config.id,
            body.0,
            body.1
        );
        self.save_current_position();
    }

    fn save_current_position(&self) {
        let body = self.layout.borrow().body_box;
        let Some(world) = self.world.upgrade() else {
            return;
        };
        let area = self.bound_area.get();
        let local = gd::pet_local_in_area(area, body);
        let key = self.monitor_key.borrow().clone();
        world.save_position_on_monitor(&self.config.id, key.as_deref(), local.0, local.1);
    }

    fn pointer_down_at(&self, button: PointerButton, pos: (f64, f64), now: Instant) {
        // 用户直接上手（点击/拖拽）即接管桌宠：撤销外部占用锁。
        crate::driver::revoke_lock_by_user();
        let _events = self.with_motion_ctx_at(now, |ctx| {
            self.motion
                .drag
                .borrow_mut()
                .pointer_down(button, pos, now, ctx)
        });
    }

    fn pointer_move_at(&self, pos: (f64, f64), now: Instant) {
        let events = self.with_motion_ctx_at(now, |ctx| {
            self.motion.drag.borrow_mut().pointer_move(pos, now, ctx)
        });
        for event in events {
            log::info!("pet[{}]: drag event {event:?}", self.config.id);
        }
    }

    fn pointer_up_at(&self, pos: (f64, f64), now: Instant) {
        let events = self.with_motion_ctx_at(now, |ctx| {
            self.motion.drag.borrow_mut().pointer_up(pos, now, ctx)
        });
        for event in events {
            log::info!("pet[{}]: drag event {event:?}", self.config.id);
        }
        // 松手后确保绑定屏与身体中心一致（抛掷分支随飞行继续跨屏）。
        self.sync_monitor_for_body(true);
    }

    fn perform_normal_click(&self, now: Instant) {
        let events =
            self.with_motion_ctx_at(now, |ctx| self.motion.drag.borrow_mut().on_click(now, ctx));
        for event in events {
            log::debug!("pet[{}]: click event {event:?}", self.config.id);
        }
    }

    fn on_click_at(&self, now: Instant) {
        {
            let drag = self.motion.drag.borrow();
            if drag.is_active() || drag.just_dragged(now) {
                return;
            }
        }
        let phase = self.sleep.borrow().phase();
        match flow::click_dispatch(phase) {
            ClickDispatch::Normal => self.perform_normal_click(now),
            ClickDispatch::CancelSleepThenNormal => {
                // 桌面端顺序：先同步取消本地睡眠态（不播 end、不播收尾），再普通点击。
                self.with_flow_port(|port| {
                    let mut flow = self.flow.borrow_mut();
                    flow.apply_sleep(&SleepState::Awake, &self.sleep, port);
                });
                self.perform_normal_click(now);
            }
            ClickDispatch::WakeAndSquash => {
                self.start_squash(now, SQ_SQUASH);
                self.play_click_sound();
                self.request_wake();
            }
        }
        // 与悬浮窗统一的左键短按：打开（或收起）快捷输入面板。
        if let Some(world) = self.world.upgrade() {
            world.toggle_prompt();
        }
    }

    fn play_impact_at(&self, speed: f64, now: Instant) {
        let events = self.with_motion_ctx_at(now, |ctx| {
            self.motion.drag.borrow_mut().on_impact(speed, ctx)
        });
        for event in events {
            log::info!("pet[{}]: impact event {event:?}", self.config.id);
        }
    }

    fn step_drag_follow(&self, now: Instant, dt: f64) {
        if !self.motion.drag.borrow().is_dragging() {
            return;
        }
        let next = self.with_motion_ctx_at(now, |ctx| {
            self.motion.drag.borrow_mut().step_follow(dt, ctx)
        });
        if let Some((x, y)) = next {
            self.set_body_box(x, y);
            self.sync_monitor_for_body(false);
        }
    }

    fn integrate_flight(&self, dt: f64) -> Option<FlightStep> {
        if !self.motion.flight.borrow().is_flying() {
            return None;
        }
        let step = self.motion.flight.borrow_mut().step(dt);
        self.motion.velocity.set(step.velocity);
        Some(step)
    }

    fn finish_flight_step(&self, now: Instant, step: FlightStep) {
        self.set_body_box(step.box_pos.0, step.box_pos.1);
        self.sync_monitor_for_body(true);
        self.motion.velocity.set(step.velocity);
        let physics = self.config.entry.physics;
        let resting = step.at_rest && !step.disturbed;
        self.motion.tilt.borrow_mut().follow(
            step.velocity.0,
            step.velocity.1,
            resting,
            &physics,
            now,
        );
        if let Some(vy) = step.landing_vy {
            self.start_squash(now, physics::landing_squash(vy));
        }
        if resting {
            self.stop_flight_at(now);
            self.save_current_position();
            log::info!(
                "pet[{}]: flight settled at ({:.1}, {:.1})",
                self.config.id,
                step.box_pos.0,
                step.box_pos.1
            );
        }
    }

    fn fly_victim(&self, velocity: (f64, f64), now: Instant) {
        if self.motion.flight.borrow().is_flying() {
            self.motion
                .flight
                .borrow_mut()
                .set_velocity(velocity.0, velocity.1);
            self.motion.velocity.set(velocity);
        } else {
            let box_pos = self.motion.box_pos.get();
            self.start_flight_at(box_pos.0, box_pos.1, velocity.0, velocity.1, now);
        }
        self.play_impact_at(velocity.0.hypot(velocity.1), now);
    }

    fn request_sleep(&self) -> bool {
        let outcome = {
            let mut rng = || next_random(&self.rng_state);
            sleep::plan_sleep_start(
                &self.config.entry.animations,
                &self.config.entry.sleep_start_texts,
                self.sleep.borrow().sleeping(),
                &mut rng,
            )
        };
        match outcome {
            sleep::SleepStartOutcome::AlreadySleeping => true,
            sleep::SleepStartOutcome::NoSleepAnimations => {
                log::warn!(
                    "pet[{}]: no usable sleep animations; refusing to sleep",
                    self.config.id
                );
                false
            }
            sleep::SleepStartOutcome::Started { names, say } => {
                let now = Instant::now();
                let state = SleepState::Asleep(names);
                self.with_flow_port_at(now, |port| {
                    let mut flow = self.flow.borrow_mut();
                    flow.apply_sleep(&state, &self.sleep, port);
                });
                if let Some(say) = say {
                    self.speak_local(&say.text, say.anim);
                }
                self.sync_bubble_ui(now);
                log::info!(
                    "pet[{}]: sleep requested (anim={})",
                    self.config.id,
                    self.anim.borrow().current_anim
                );
                true
            }
        }
    }

    fn request_wake(&self) {
        let phase = self.sleep.borrow().phase();
        let was_sleeping = self.sleep.borrow().sleeping();
        let plan = {
            let mut rng = || next_random(&self.rng_state);
            sleep::plan_sleep_wake(
                &self.config.entry.sleep_end_texts,
                phase,
                was_sleeping,
                &mut rng,
            )
        };
        if plan.stop_walk {
            self.walk.borrow_mut().stop();
            self.walk_clock.set(None);
        }
        let now = Instant::now();
        self.with_flow_port_at(now, |port| {
            let mut flow = self.flow.borrow_mut();
            flow.apply_sleep(&SleepState::Awake, &self.sleep, port);
        });
        if let Some(say) = plan.say {
            self.speak_local(&say.text, say.anim);
        }
        self.sync_bubble_ui(now);
        log::info!(
            "pet[{}]: wake requested (anim={})",
            self.config.id,
            self.anim.borrow().current_anim
        );
    }

    fn speak_local(&self, text: &str, anim: bool) {
        self.speak_local_with(text, anim, None);
    }

    fn speak_local_with(&self, text: &str, anim: bool, duration_ms: Option<u64>) {
        let now = Instant::now();
        self.with_flow_port_at(now, |port| {
            let mut flow = self.flow.borrow_mut();
            let mut rng = || next_random(&self.rng_state);
            flow.speak(text, None, None, duration_ms, Some(anim), port, &mut rng);
        });
        self.sync_bubble_ui(now);
    }

    fn on_click(&self) {
        self.on_click_at(Instant::now());
    }

    fn try_move(&self, preferred: Option<&str>) -> MoveOutcome {
        let metrics = self.metrics();
        let box_pos = self.motion.box_pos.get();
        let center_global = (box_pos.0 + metrics.half_w, box_pos.1 + metrics.half_h);
        let space = self.current_walk_space();
        let center = space.local_center(center_global);
        let facing = self.anim.borrow().facing;
        let is_flying = self.motion.flight.borrow().is_flying();
        let mut played: Option<String> = None;
        let mut committed: Option<WalkCommit> = None;
        let outcome = {
            let mut walk = self.walk.borrow_mut();
            let mut ctx = WalkCtx {
                metrics,
                viewport: space.size,
                center,
                facing,
                moves: &self.config.entry.animations.moves,
                is_flying,
                areas: Some(space.local_areas.clone()),
                on_play: &mut |name: &str| played = Some(name.to_owned()),
                on_commit: &mut |commit: WalkCommit| committed = Some(commit),
            };
            let mut rng = || next_random(&self.rng_state);
            walk.try_move(preferred, &mut ctx, &mut rng)
        };
        let _ = committed;
        if let Some(name) = played {
            let mut anim = self.anim.borrow_mut();
            anim.once = true;
            anim.current_anim = name;
        }
        outcome
    }

    fn say_refusal(&self) {
        let text = {
            let mut rng = || next_random(&self.rng_state);
            sleep::pick_sleep_text(&self.config.entry.sleep_refuse_texts, &mut rng)
        };
        if let Some(text) = text {
            self.speak_local_with(&text, false, Some(8000));
        } else {
            log::info!(
                "pet[{}]: sleep refusal without any refuse text configured",
                self.config.id
            );
        }
    }

    fn home_action(&self) {
        let now = Instant::now();
        self.motion.drag.borrow_mut().stop_follow();
        self.stop_autonomy();
        self.stop_flight_at(now);
        if let Some(world) = self.world.upgrade() {
            world.clear_position(&self.config.id);
        }
        let areas = self
            .world
            .upgrade()
            .map(|world| world.monitor_rects.borrow().clone())
            .unwrap_or_else(|| vec![self.bound_area.get()]);
        let home_index = areas.first().map_or(0, |first| {
            gd::monitor_index_for_point(&areas, first.x, first.y).unwrap_or(0)
        });
        let area = areas
            .get(home_index)
            .copied()
            .unwrap_or(self.bound_area.get());
        let body = gd::anchor_body_in_area(
            self.config.size,
            self.config.position.corner,
            self.config.position.margin_x,
            self.config.position.margin_y,
            area,
        );
        self.bind_monitor_index(home_index);
        self.set_body_box(body.0, body.1);
        self.sync_spill();
        log::info!(
            "pet[{}]: home at ({:.1}, {:.1})",
            self.config.id,
            body.0,
            body.1
        );
    }

    fn show_about(&self) {
        let text = menu::about_text();
        let title = i18n::t("pa.about.title");
        log::info!("pet[{}]: about: {}", self.config.id, text);
        *self.last_about.borrow_mut() = Some(text.clone());
        let _ = self.about_popup.borrow_mut().take();
        let window = gtk4::Window::new();
        window.set_title(Some(&title));
        window.set_default_size(360, 200);
        window.set_decorated(false);
        window.set_resizable(false);
        window.add_css_class("dsh-about-window");
        window.init_layer_shell();
        window.set_layer(Layer::Top);
        window.set_namespace(Some("bot-glance-about"));
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Top, true);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_exclusive_zone(0);
        let width = 360;
        let height = 200;
        let area = self.bound_area.get();
        let monitor = self.world.upgrade().and_then(|world| {
            let infos = world.monitors.borrow();
            let key = self.monitor_key.borrow().clone();
            match key {
                Some(key) => infos
                    .iter()
                    .find(|info| info.key == key)
                    .map(|info| info.monitor.clone()),
                None => infos.first().map(|info| info.monitor.clone()),
            }
        });
        if let Some(monitor) = monitor {
            window.set_monitor(Some(&monitor));
        }
        window.set_margin(Edge::Left, ((area.width as i32 - width) / 2).max(0));
        window.set_margin(Edge::Top, ((area.height as i32 - height) / 2).max(0));
        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        card.add_css_class("dsh-about-card");
        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let title_label = gtk4::Label::new(Some(&title));
        title_label.add_css_class("dsh-popup-title");
        title_label.set_xalign(0.0);
        title_label.set_hexpand(true);
        let close = crate::icons::icon_button(
            crate::icons::Icon::Close,
            14,
            &i18n::t("pa.about.close"),
            "dsh-btn-icon",
        );
        header.append(&title_label);
        header.append(&close);
        let body = gtk4::Label::new(Some(&text));
        body.add_css_class("dsh-popup-muted");
        body.set_wrap(true);
        body.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        body.set_max_width_chars(44);
        body.set_xalign(0.0);
        body.set_justify(gtk4::Justification::Left);
        card.append(&header);
        card.append(&body);
        window.set_child(Some(&card));
        if let Some(world) = self.world.upgrade() {
            world.application.add_window(&window);
        }
        let popup = Rc::new(AboutPopup::new(window));
        {
            let weak = Rc::downgrade(&popup);
            close.connect_clicked(move |_| {
                if let Some(popup) = weak.upgrade() {
                    popup.hide();
                }
            });
        }
        {
            let keys = gtk4::EventControllerKey::new();
            keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
            let weak = Rc::downgrade(&popup);
            keys.connect_key_pressed(move |_, key, _, _| {
                if key == gtk4::gdk::Key::Escape {
                    if let Some(popup) = weak.upgrade() {
                        popup.hide();
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            popup.window.add_controller(keys);
        }
        {
            let weak = Rc::downgrade(&popup);
            popup
                .window
                .connect_notify_local(Some("is-active"), move |window, _| {
                    if window.is_active() {
                        return;
                    }
                    if let Some(popup) = weak.upgrade() {
                        if popup.window.is_visible() {
                            popup.hide();
                        }
                    }
                });
        }
        popup.window.set_keyboard_mode(KeyboardMode::OnDemand);
        popup.window.present();
        close.grab_focus();
        *self.about_popup.borrow_mut() = Some(popup);
    }

    fn menu_tree(&self) -> Vec<MenuNode> {
        let sleeping = self.sleep.borrow().sleeping();
        let ds_bot_bound = self
            .world
            .upgrade()
            .is_some_and(|world| (world.actions.ds_bot_bound)());
        let dsh_main_available = self
            .world
            .upgrade()
            .is_some_and(|world| (world.actions.dsh_main_available)());
        let balance_enabled = self
            .world
            .upgrade()
            .is_some_and(|world| world.balance_enabled.get());
        let more = crate::driver::menu_entries()
            .into_iter()
            .map(|(owner, label)| menu::MenuMoreItem { owner, label })
            .collect::<Vec<_>>();
        menu::build_native_menu_with_more(
            &self.config.entry.animations,
            self.config.entry.menu.as_deref(),
            menu::NativeMenuFlags {
                sleeping,
                has_sleep: menu::has_usable_sleep(&self.config.entry.animations),
                ds_bot_bound,
                dsh_main_available,
                balance_enabled,
            },
            menu::meme_menu_leaf(!self.memes.is_empty()),
            &more,
        )
    }

    fn handle_menu_leaf(self: &Rc<Self>, leaf: &MenuLeaf) {
        let sleeping = self.sleep.borrow().sleeping();
        let locked = false;
        if menu::sleep_blocked(leaf, sleeping, locked) {
            log::info!(
                "pet[{}]: menu action {:?} refused while sleeping",
                self.config.id,
                leaf.action
            );
            self.say_refusal();
            return;
        }
        // 第三方菜单项：把点击按 owner + label 回给注册它的驱动客户端。
        if leaf.action == Some(menu::MenuAction::ThirdParty) {
            let clicked = leaf
                .owner
                .as_deref()
                .is_some_and(|owner| crate::driver::click_menu(owner, &leaf.label));
            if !clicked {
                log::debug!(
                    "pet[{}]: third-party menu item {:?} has no live driver owner",
                    self.config.id,
                    leaf.label
                );
            }
            return;
        }
        let facing = self.anim.borrow().facing;
        let commands = menu::dispatch_menu_action(
            leaf,
            false,
            facing,
            &self.config.entry.animations,
            sleeping,
            locked,
        );
        self.apply_menu_commands(&commands);
    }

    fn apply_menu_commands(self: &Rc<Self>, commands: &[MenuCommand]) {
        let now = Instant::now();
        for command in commands {
            match command {
                MenuCommand::FaceLeft => {
                    self.anim.borrow_mut().facing = Facing::Left;
                    self.apply_visual_transform(now);
                }
                MenuCommand::StopMotion => self.stop_autonomy(),
                MenuCommand::PlayOnce(name) => self.play_once_anim(name),
                MenuCommand::ShowBalance => self.start_manual_balance_query(),
                MenuCommand::TryMove(name) => {
                    let outcome = self.try_move(Some(name));
                    if matches!(outcome, MoveOutcome::Busy) {
                        log::info!(
                            "pet[{}]: menu move {:?} is busy; keeping current animation",
                            self.config.id,
                            name
                        );
                    }
                    let extra = menu::resolve_move_outcome(&outcome, name);
                    if !extra.is_empty() {
                        self.apply_menu_commands(&extra);
                    }
                }
                MenuCommand::OpenMemePicker => self.open_meme_picker(),
                MenuCommand::ShowMeme(name) => self.show_meme(name),
                MenuCommand::Sleep => {
                    let _ = self.request_sleep();
                }
                MenuCommand::Wake => self.request_wake(),
                MenuCommand::Home => self.home_action(),
                MenuCommand::Reload => {
                    if let Some(world) = self.world.upgrade() {
                        world.reload_from_disk();
                    }
                }
                MenuCommand::OpenMain => {
                    if let Some(world) = self.world.upgrade() {
                        (world.actions.open_main)();
                    }
                }
                MenuCommand::Prompt => {
                    if let Some(world) = self.world.upgrade() {
                        world.toggle_prompt();
                    }
                }
                MenuCommand::BigBang => {
                    if let Some(world) = self.world.upgrade() {
                        world.open_big_bang_from_selection();
                    }
                }
                MenuCommand::NewChat => {
                    if let Some(world) = self.world.upgrade() {
                        (world.actions.new_chat)();
                    }
                }
                MenuCommand::Reconnect => {
                    if let Some(world) = self.world.upgrade() {
                        (world.actions.reconnect)();
                    }
                }
                MenuCommand::OpenSettings => {
                    if let Some(world) = self.world.upgrade() {
                        (world.actions.open_settings)();
                    }
                }
                MenuCommand::About => self.show_about(),
                MenuCommand::Quit => {
                    if let Some(world) = self.world.upgrade() {
                        world.application.quit();
                    }
                }
            }
        }
    }

    #[cfg(test)]
    fn popup_menu(self: &Rc<Self>) {
        let at = {
            let layout = self.layout.borrow();
            let (x, y, width, height) = geometry::hit_rect_i32(&layout.hit_rect);
            (
                f64::from(x) + f64::from(width) / 2.0,
                f64::from(y) + f64::from(height) / 2.0,
            )
        };
        self.popup_menu_at(at);
    }

    fn popup_menu_at(self: &Rc<Self>, at: (f64, f64)) {
        if self.motion.drag.borrow().menu_blocked(Instant::now()) {
            log::debug!(
                "pet[{}]: right-click menu suppressed while dragging",
                self.config.id
            );
            return;
        }
        let tree = self.menu_tree();
        if tree.is_empty() {
            return;
        }
        if let Some(old) = self.menu_popup.borrow_mut().take() {
            old.popdown();
            old.unparent();
        }
        let group = gio::SimpleActionGroup::new();
        let menu = gio::Menu::new();
        let mut counter = 0usize;
        append_menu_nodes(
            &menu,
            &tree,
            &group,
            &mut counter,
            self.world.clone(),
            &self.config.id,
        );
        self.window.insert_action_group("pet-menu", Some(&group));
        let popover = gtk4::PopoverMenu::from_model(Some(&menu));
        popover.add_css_class("dsh-popover");
        popover.set_parent(&self.fixed);
        popover.set_has_arrow(false);
        // `fixed` 是整个带气泡边距的窗口（比角色大一圈），不指定指向点时默认按父控件
        // 左上/边角弹，菜单会出现在离角色很远的地方；必须指到右键落在 `fixed` 里的坐标。
        let rect = gtk4::gdk::Rectangle::new(at.0.round() as i32, at.1.round() as i32, 1, 1);
        popover.set_pointing_to(Some(&rect));
        popover.set_position(gtk4::PositionType::Bottom);
        popover.popup();
        *self.menu_popup.borrow_mut() = Some(popover);
    }

    /// 打开本地表情包缩略图面板：点一张即播该表情包气泡（同一时间只留一个面板）。
    fn open_meme_picker(self: &Rc<Self>) {
        if self.memes.is_empty() {
            return;
        }
        if let Some(old) = self.meme_popup.borrow_mut().take() {
            old.popdown();
            old.unparent();
        }
        let flow = gtk4::FlowBox::new();
        flow.add_css_class("dsh-pet-meme-picker");
        flow.set_selection_mode(gtk4::SelectionMode::None);
        flow.set_homogeneous(true);
        flow.set_max_children_per_line(5);
        flow.set_min_children_per_line(2);
        flow.set_row_spacing(6);
        flow.set_column_spacing(6);
        for entry in &self.memes {
            let picture = gtk4::Picture::new();
            picture.set_content_fit(gtk4::ContentFit::Contain);
            picture.set_can_shrink(true);
            picture.set_size_request(MEME_THUMB_PX, MEME_THUMB_PX);
            match gtk4::gdk_pixbuf::Pixbuf::from_file_at_scale(
                &entry.path,
                MEME_THUMB_PX,
                MEME_THUMB_PX,
                true,
            ) {
                Ok(pixels) => picture.set_paintable(Some(&meme_texture(&pixels))),
                Err(error) => log::debug!(
                    "pet[{}]: cannot load meme {:?}: {error}",
                    self.config.id,
                    entry.path.display().to_string()
                ),
            }
            let button = gtk4::Button::new();
            button.add_css_class("flat");
            button.set_tooltip_text(Some(&entry.desc));
            button.set_child(Some(&picture));
            let weak = Rc::downgrade(self);
            let name = entry.name.clone();
            button.connect_clicked(move |_| {
                let Some(instance) = weak.upgrade() else {
                    return;
                };
                if let Some(popover) = instance.meme_popup.borrow_mut().take() {
                    popover.popdown();
                    popover.unparent();
                }
                instance.show_meme(&name);
            });
            flow.append(&button);
        }
        let scroller = gtk4::ScrolledWindow::new();
        scroller.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
        scroller.set_propagate_natural_height(true);
        scroller.set_max_content_height(MEME_THUMB_PX * 4);
        scroller.set_child(Some(&flow));

        let popover = gtk4::Popover::new();
        popover.add_css_class("dsh-popover");
        popover.set_parent(&self.fixed);
        popover.set_has_arrow(false);
        popover.set_child(Some(&scroller));
        let layout = self.layout.borrow().clone();
        let rect = gtk4::gdk::Rectangle::new(
            layout.body_box.0.round() as i32,
            layout.body_box.1.round() as i32,
            layout.body_size.0.round().max(1.0) as i32,
            1,
        );
        popover.set_pointing_to(Some(&rect));
        popover.set_position(gtk4::PositionType::Bottom);
        popover.popup();
        *self.meme_popup.borrow_mut() = Some(popover);
    }

    /// 点播一张表情包：说话气泡显示图片与表情名（不调用模型、不把提示词描述当台词）。
    fn show_meme(self: &Rc<Self>, name: &str) {
        let Some(entry) = memes::lookup(&self.memes, name) else {
            log::debug!(
                "pet[{}]: meme {name:?} is not available locally",
                self.config.id
            );
            return;
        };
        log::info!("pet[{}]: play meme {name:?}", self.config.id);
        self.say(&LocalSay {
            text: entry.say_text(),
            image: Some(entry.name.clone()),
            url: None,
            duration: Some(6_000),
            anim: Some(false),
        });
    }

    fn handle_file_drop(self: &Rc<Self>, paths: Vec<PathBuf>) {
        if let Some(world) = self.world.upgrade() {
            world.show_prompt_with_paths(paths);
        }
    }

    fn handle_text_drop(self: &Rc<Self>, text: String) {
        if let Some(world) = self.world.upgrade() {
            if crate::widget::text_prefers_big_bang(&text) {
                world.open_big_bang(text);
            } else {
                world.show_prompt_with_text(&text);
            }
        }
    }

    fn install_events(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.window.connect_realize(move |window| {
            if let Some(clock) = window.frame_clock() {
                let weak = weak.clone();
                clock.connect_before_paint(move |clock| {
                    if let Some(instance) = weak.upgrade() {
                        instance.on_before_paint(clock);
                    }
                });
            }
        });
        let click = gtk4::GestureClick::new();
        click.set_button(1);
        {
            let weak = Rc::downgrade(self);
            click.connect_pressed(move |_, _, x, y| {
                if let Some(instance) = weak.upgrade() {
                    let global = instance.pointer_global((x, y));
                    instance.pointer_down_at(PointerButton::Left, global, Instant::now());
                }
            });
        }
        {
            let weak = Rc::downgrade(self);
            click.connect_released(move |_, _, x, y| {
                if let Some(instance) = weak.upgrade() {
                    let global = instance.pointer_global((x, y));
                    let now = Instant::now();
                    // layer-shell 切换输出会重建 surface，等 GTK 派发完本次松手再重绑。
                    if instance.motion.drag.borrow().is_dragging() {
                        glib::idle_add_local_once(move || instance.pointer_up_at(global, now));
                    } else {
                        instance.pointer_up_at(global, now);
                        instance.on_click_at(now);
                    }
                }
            });
        }
        self.fixed.add_controller(click);
        let motion = gtk4::EventControllerMotion::new();
        {
            let weak = Rc::downgrade(self);
            motion.connect_motion(move |_, x, y| {
                if let Some(instance) = weak.upgrade() {
                    let global = instance.pointer_global((x, y));
                    instance.pointer_move_at(global, Instant::now());
                }
            });
        }
        self.fixed.add_controller(motion);
        let right = gtk4::GestureClick::new();
        right.set_button(3);
        {
            let weak = Rc::downgrade(self);
            right.connect_released(move |_, _, x, y| {
                if let Some(instance) = weak.upgrade() {
                    instance.popup_menu_at((x, y));
                }
            });
        }
        self.fixed.add_controller(right);
        let weak = Rc::downgrade(self);
        crate::widget::install_smart_drop(
            &self.fixed,
            {
                let weak = weak.clone();
                move |paths| {
                    if let Some(instance) = weak.upgrade() {
                        instance.handle_file_drop(paths);
                    }
                }
            },
            move |text| {
                if let Some(instance) = weak.upgrade() {
                    instance.handle_text_drop(text);
                }
            },
        );
        let middle = gtk4::GestureClick::new();
        middle.set_button(2);
        let weak = Rc::downgrade(self);
        middle.connect_released(move |_, _, _, _| {
            if let Some(instance) = weak.upgrade() {
                if let Some(world) = instance.world.upgrade() {
                    world.open_big_bang_from_selection();
                }
            }
        });
        self.fixed.add_controller(middle);
        let bubble_click = gtk4::GestureClick::new();
        bubble_click.set_button(1);
        let weak = Rc::downgrade(self);
        bubble_click.connect_released(move |_, _, _, _| {
            if let Some(instance) = weak.upgrade() {
                instance.on_bubble_click_at(Instant::now());
            }
        });
        self.bubble_box.add_controller(bubble_click);
        // 清单按钮与「收起」按钮：先改展开态，再重排气泡与输入区（不抢键盘焦点）。
        let weak = Rc::downgrade(self);
        progress::ProgressUi::connect_actions(&self.progress_ui, move || {
            if let Some(instance) = weak.upgrade() {
                instance.sync_bubble_ui(Instant::now());
            }
        });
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
        let motion = format!(
            "body=({:.1},{:.1}) drag={} flight={}",
            self.motion.box_pos.get().0,
            self.motion.box_pos.get().1,
            self.motion.drag.borrow().is_dragging(),
            self.motion.flight.borrow().is_flying()
        );
        let (bubble_slot, _, bubble_image, _) = self.bubble_view();
        let bubble_label = match bubble_image.as_deref() {
            Some(image) => format!("{}+image:{image}", bubble_slot_name(bubble_slot)),
            None => bubble_slot_name(bubble_slot).to_owned(),
        };
        let work_state = self.work_status.borrow().state;
        format!(
            "id={} assetRoot={} extra={} size={} anim={} once={} seq={} facing={} layer={} input={} sleep={} work={} bubble={} {motion} window={}x{}@({},{})",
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
            if !self.input_region_applied.get() {
                if self.crop_mode.get() {
                    "cropped"
                } else {
                    "pending"
                }
            } else if self.applied_region.borrow().len() > 1 {
                "hit-box+bubble"
            } else {
                "hit-box"
            },
            sleep_label,
            work_state.map_or("idle", WorkState::as_str),
            bubble_label,
            layout.window_size.0.round() as i32,
            layout.window_size.1.round() as i32,
            layout.window_pos.0,
            layout.window_pos.1
        )
    }
}

fn append_menu_nodes(
    menu: &gio::Menu,
    nodes: &[MenuNode],
    group: &gio::SimpleActionGroup,
    counter: &mut usize,
    world: Weak<PetWorld>,
    pet_id: &str,
) {
    for node in nodes {
        match node {
            MenuNode::Leaf(leaf) => {
                let name = format!("item-{}", *counter);
                *counter += 1;
                let action = gio::SimpleAction::new(&name, None);
                let weak_world = world.clone();
                let pet_id = pet_id.to_owned();
                let label = leaf.label.clone();
                let action_leaf = leaf.clone();
                action.connect_activate(move |_, _| {
                    if let Some(world) = weak_world.upgrade() {
                        if let Some(instance) = world.find(&pet_id) {
                            instance.handle_menu_leaf(&action_leaf);
                        }
                    }
                });
                group.add_action(&action);
                menu.append(Some(&label), Some(&format!("pet-menu.{name}")));
            }
            MenuNode::Branch {
                label, children, ..
            } => {
                let submenu = gio::Menu::new();
                append_menu_nodes(&submenu, children, group, counter, world.clone(), pet_id);
                menu.append_submenu(Some(label), &submenu);
            }
        }
    }
}

impl Drop for PetInstance {
    fn drop(&mut self) {
        if let Some(popover) = self.menu_popup.borrow_mut().take() {
            popover.popdown();
            popover.unparent();
        }
        if let Some(popover) = self.meme_popup.borrow_mut().take() {
            popover.popdown();
            popover.unparent();
        }
        if let Some(display) = gtk4::gdk::Display::default() {
            gtk4::style_context_remove_provider_for_display(&display, &self.bubble_provider);
        }
        self.picture
            .set_paintable(None::<&gtk4::gdk::MemoryTexture>);
        self.player.borrow_mut().player.take();
        self.window.destroy();
    }
}

/// 关于浮卡：统一风格的 layer-shell 无边框窗口，Esc 或失焦收起。
struct AboutPopup {
    window: gtk4::Window,
}

impl AboutPopup {
    fn new(window: gtk4::Window) -> Self {
        Self { window }
    }

    fn hide(&self) {
        self.window.set_visible(false);
        self.window.set_keyboard_mode(KeyboardMode::None);
    }
}

impl Drop for AboutPopup {
    fn drop(&mut self) {
        self.window.destroy();
    }
}

struct InitialInstance {
    available_idles: Vec<String>,
    initial_anim: String,
    initial_player: PetPlayer,
    layout: PetLayout,
    bound_area: Rect,
    monitor_key: Option<String>,
    monitor: Option<gtk4::gdk::Monitor>,
    rng_seed: u64,
}

/// 一个没有真实宿主时的空动作集合（只用于旧单测/离线启动包装）。
fn default_actions() -> Actions {
    Actions::stub()
}

/// 非 DSH 后端（如 Alma）长时间运行时，桌宠工作台词的自动轮换间隔。
const BOT_WORK_ROTATE_INTERVAL: Duration = Duration::from_secs(6);
/// 非 DSH 后端进入终态（完成/出错）后在桌宠气泡上的停留时长，到期自动回到待机。
const BOT_TERMINAL_HOLD: Duration = Duration::from_secs(5);

fn work_bubble_target(
    backend: BackendId,
    session_id: String,
) -> crate::window_router::BackendWindowTarget {
    crate::window_router::BackendWindowTarget::conversation(backend, session_id)
}

/// 跨来源共用一个展示时钟。输入快照始终是最新的，只合并繁忙期间的普通台词；
/// 不缓存事件队列，也不让每次输入延长截止时间。
#[derive(Default)]
struct WorkPace {
    shown_at: Option<Instant>,
    pending: bool,
}

impl WorkPace {
    fn ready(&self, now: Instant) -> bool {
        self.shown_at
            .is_none_or(|last| now.saturating_duration_since(last) >= BOT_WORK_ROTATE_INTERVAL)
    }

    fn present(&mut self, snapshot: &WorkStatusSnapshot, now: Instant) -> bool {
        let ordinary = progress::summary_state(snapshot.state)
            && snapshot
                .progress
                .as_ref()
                .is_none_or(ProgressList::is_empty);
        self.pending = ordinary && !self.ready(now);
        if !self.pending {
            self.shown_at = ordinary.then_some(now);
        }
        !self.pending
    }
}

#[test]
fn work_pace_coalesces_interleaved_sessions_but_not_attention_or_progress() {
    let now = Instant::now();
    let mut pace = WorkPace::default();
    let mut snap = WorkStatusSnapshot {
        state: Some(WorkState::Working),
        ..Default::default()
    };
    let mut changes = 0;
    for idx in 0..35 {
        snap.session_id = Some(format!("s{}", idx % 3));
        snap.task = Some(idx.to_string());
        changes += usize::from(pace.present(&snap, now + Duration::from_millis(idx * 100)));
    }
    assert_eq!(changes, 1);
    assert!(pace.pending && pace.ready(now + BOT_WORK_ROTATE_INTERVAL));
    assert!(pace.present(&snap, now + BOT_WORK_ROTATE_INTERVAL));
    assert!(!pace.pending);
    let later = now + BOT_WORK_ROTATE_INTERVAL;
    for state in [WorkState::Waiting, WorkState::Error, WorkState::Success] {
        snap.state = Some(state);
        assert!(pace.present(&snap, later));
        snap.state = Some(WorkState::Working);
        assert!(pace.present(&snap, later));
    }
    snap.progress =
        bot_glance_backend_api::progress::parse_progress(&serde_json::json!([{"content":"check"}]));
    assert!(pace.present(&snap, later));
    assert!(pace.present(&WorkStatusSnapshot::default(), later));
    assert!(!pace.pending);
}

/// 多实例桌宠管理器。
pub struct PetWorld {
    instances: RefCell<Vec<Rc<PetInstance>>>,
    screen: Cell<(i32, i32)>,
    layer_name: Cell<&'static str>,
    roots: RefCell<PetRoots>,
    provider: gtk4::CssProvider,
    timer: RefCell<Option<glib::SourceId>>,
    application: gtk4::Application,
    actions: Actions,
    config_path: RefCell<Option<PathBuf>>,
    done_toast_secs: Cell<u64>,
    prompt_host: RefCell<Option<Rc<crate::widget::PromptHost>>>,
    toast_host: RefCell<Option<Rc<crate::widget::ToastHost>>>,
    last_motion: Cell<Option<Instant>>,
    work_machine: RefCell<WorkStatusMachine>,
    work_snapshot: RefCell<WorkStatusSnapshot>,
    work_pace: RefCell<WorkPace>,
    shown_work_target: RefCell<Option<crate::window_router::BackendWindowTarget>>,
    work_tick: Cell<u64>,
    /// 非 DSH 后端（如 Alma）当前是否正驱动桌宠工作态与台词轮换。
    bot_work_active: Cell<bool>,
    bot_work_state: Cell<Option<WorkState>>,
    bot_work_session: RefCell<Option<String>>,
    bot_work_target: RefCell<Option<crate::window_router::BackendWindowTarget>>,
    bot_phrase_rotated_at: Cell<Option<Instant>>,
    bot_last_phrase: RefCell<Option<String>>,
    bot_phrase_cursor: Cell<usize>,
    /// 当前已枚举到的 GDK 显示器快照（空时回退单屏兜底）。
    monitors: RefCell<Vec<MonitorInfo>>,
    /// 显示器几何矩形（逻辑坐标）快照，供多显示器走位/抛掷/钳制。
    monitor_rects: RefCell<Vec<Rect>>,
    /// 多屏漫游空间（主输出 hull 比例空间 + 局部并集）；单屏回退为一块屏。
    walk_space: RefCell<gd::WalkAreaSpace>,
    monitor_tracker: RefCell<Option<Rc<MonitorTracker>>>,
    /// 事件自带的工具级安全摘要（`StatusChanged.task`）；有值时气泡显示它，不再轮换气氛台词。
    bot_work_task: RefCell<Option<String>>,
    /// 当前会话的只读任务清单（`StatusChanged.progress`）：带会话 id，换会话即失效。
    work_progress: RefCell<Option<(String, ProgressList)>>,
    balance_enabled: Cell<bool>,
    magpie_url: RefCell<String>,
    magpie_url_explicit: Cell<bool>,
    balance_interval_secs: Cell<Option<f64>>,
    balance_started_at: Cell<Instant>,
    balance_last_query: Cell<Option<Instant>>,
    balance_in_flight: Cell<bool>,
    balance_reading: RefCell<Option<BalanceReading>>,
    quota_rules: RefCell<quota::Rules>,
    quota_tracker: RefCell<quota::Tracker>,
    quota_generation: Cell<u64>,
    balance_manual_pending: Cell<bool>,
}

fn balance_interval_from_merged(merged: &config::MergedConfig) -> Option<f64> {
    let configured = merged
        .entries
        .first()
        .and_then(|(_, entry)| entry.events_refresh_sec.get("balance").copied());
    balance::refresh_interval_secs(configured)
}

/// 解析素材根与用户覆盖根：下载到 bot-glance 管理目录的素材不叠加 dsh-pet 的用户主配置（
/// 避免旧插件的 display=web / none 把下载来的素材隐藏）；显式指定或 profile 里的素材仍按旧规则。
fn asset_roots(config: &Config) -> Option<PetRoots> {
    let managed = assets::managed_root();
    let assets =
        assets::locate_with_managed(&config.dsh.home, &config.pet.assets_dir, managed.as_deref())?;
    let managed_selected = managed.as_deref().is_some_and(|root| assets.root == root);
    let user_root = if managed_selected {
        assets.root.clone()
    } else {
        config::user_root(
            &config.dsh.home,
            std::env::var("DSH_PET_DATA_DIR").ok().as_deref(),
        )
    };
    Some(PetRoots {
        package_root: assets.root,
        user_root,
    })
}

impl PetWorld {
    /// 按配置尝试启动桌宠世界；只有至少创建一个实例窗口时才返回 `Some`。
    pub fn try_start(
        application: &gtk4::Application,
        config: &Config,
        screen: (i32, i32),
    ) -> Option<Rc<Self>> {
        Self::try_start_with(application, config, screen, default_actions())
    }

    /// 与 [`Self::try_start`] 相同，但由应用层注入共享 `Actions`（菜单/快捷输入/提醒条共用）。
    pub fn try_start_with(
        application: &gtk4::Application,
        config: &Config,
        screen: (i32, i32),
        actions: Actions,
    ) -> Option<Rc<Self>> {
        if config.pet.resolved_mode() != crate::config::CompanionMode::Pet {
            log::debug!("pet: companion mode is not native pet");
            return None;
        }
        let roots = asset_roots(config)?;
        let merged = match config::read_all_config(&roots, true) {
            Ok(merged) => merged,
            Err(reason) => {
                log::error!("pet: cannot read dsh-pet configuration: {reason}");
                return None;
            }
        };
        Self::start_from_merged_with(application, config, screen, roots, merged, actions)
    }

    /// 用已读取/合并的配置启动世界（`try_start` 的生产路径；测试也用它注入混合条目验证跳过粒度）。
    #[cfg(test)]
    fn start_from_merged(
        application: &gtk4::Application,
        config: &Config,
        screen: (i32, i32),
        roots: PetRoots,
        merged: config::MergedConfig,
    ) -> Option<Rc<Self>> {
        Self::start_from_merged_with(
            application,
            config,
            screen,
            roots,
            merged,
            default_actions(),
        )
    }

    fn start_from_merged_with(
        application: &gtk4::Application,
        config: &Config,
        screen: (i32, i32),
        roots: PetRoots,
        merged: config::MergedConfig,
        actions: Actions,
    ) -> Option<Rc<Self>> {
        let automation_silent = merged
            .entries
            .first()
            .is_some_and(|(_, entry)| entry.automation_silent);
        let balance_interval = balance_interval_from_merged(&merged);
        let flattened = select_pets(config::flatten_pets(&merged), &config.pet.selected);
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

        Self::apply_lines(config);
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(PET_STYLE);
        crate::style::install(&provider, "pet style");

        let monitor_tracker = MonitorTracker::new();
        let monitors = monitor_tracker
            .as_ref()
            .map_or_else(displays::enumerate_monitors, |tracker| tracker.current());
        let monitor_rects = monitor_rects_or_fallback(&monitors, screen);
        let walk_space = walk_space_for(&monitor_rects);
        let world = Rc::new(Self {
            instances: RefCell::new(Vec::new()),
            screen: Cell::new(screen),
            layer_name: Cell::new(layer_name),
            roots: RefCell::new(roots.clone()),
            provider,
            timer: RefCell::new(None),
            application: application.clone(),
            actions,
            config_path: RefCell::new(crate::config::config_path().ok()),
            done_toast_secs: Cell::new(config.widget.done_toast_secs),
            prompt_host: RefCell::new(None),
            toast_host: RefCell::new(None),
            last_motion: Cell::new(Some(Instant::now())),
            work_machine: RefCell::new(WorkStatusMachine::new(automation_silent)),
            work_snapshot: RefCell::new(WorkStatusSnapshot::default()),
            work_pace: RefCell::new(WorkPace::default()),
            shown_work_target: RefCell::new(None),
            work_tick: Cell::new(0),
            bot_work_active: Cell::new(false),
            bot_work_state: Cell::new(None),
            bot_work_session: RefCell::new(None),
            bot_work_target: RefCell::new(None),
            bot_phrase_rotated_at: Cell::new(None),
            bot_last_phrase: RefCell::new(None),
            bot_phrase_cursor: Cell::new(0),
            bot_work_task: RefCell::new(None),
            work_progress: RefCell::new(None),
            balance_enabled: Cell::new(config.pet.balance_enabled),
            magpie_url: RefCell::new(balance::resolved_magpie_url(&config.pet.magpie_url)),
            magpie_url_explicit: Cell::new(!config.pet.magpie_url.trim().is_empty()),
            balance_interval_secs: Cell::new(balance_interval),
            balance_started_at: Cell::new(Instant::now()),
            balance_last_query: Cell::new(None),
            balance_in_flight: Cell::new(false),
            balance_reading: RefCell::new(None),
            quota_rules: RefCell::new(config.pet.quota.clone()),
            quota_tracker: RefCell::new(quota::Tracker::default()),
            quota_generation: Cell::new(0),
            balance_manual_pending: Cell::new(false),
            monitors: RefCell::new(monitors.clone()),
            monitor_rects: RefCell::new(monitor_rects),
            walk_space: RefCell::new(walk_space),
            monitor_tracker: RefCell::new(None),
        });
        let instances = build_instances(&world, specs, config, &roots, layer, layer_name, screen);
        if instances.is_empty() {
            log::warn!("pet: no pet instance could start; falling back to the floating widget");
            return None;
        }
        *world.instances.borrow_mut() = instances;
        let weak: Weak<Self> = Rc::downgrade(&world);
        let timer = glib::timeout_add_local(FRAME_POLL_INTERVAL, move || match weak.upgrade() {
            Some(world) => {
                world.tick(Instant::now());
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        *world.timer.borrow_mut() = Some(timer);
        if let Some(tracker) = monitor_tracker {
            let weak = Rc::downgrade(&world);
            tracker.on_changed(move |infos| {
                if let Some(world) = weak.upgrade() {
                    world.handle_monitors_changed(infos);
                }
            });
            *world.monitor_tracker.borrow_mut() = Some(tracker);
        }
        let count = world.instances.borrow().len();
        {
            let roots = world.roots.borrow();
            log::info!(
                "pet: active with {count} instance(s), layer={layer_name}, package_assets={}, user_root={}",
                roots.package_root.display(),
                roots.user_root.display()
            );
        }
        Some(world)
    }

    /// 菜单「重载配置」：重新读取 `config.toml` 并重建实例（保留主窗口与连接桥）。
    pub(crate) fn reload_from_disk(self: &Rc<Self>) {
        match crate::config::Config::load() {
            Ok(config) => self.reload(&config),
            Err(error) => log::warn!("pet: cannot reload configuration: {error}"),
        }
    }

    /// 用给定配置重建全部桌宠实例；任一关键步骤失败保留现有实例。
    pub fn reload(self: &Rc<Self>, config: &Config) {
        if !config.pet.enabled {
            log::warn!("pet: reload skipped because pet is disabled; keeping current instances");
            return;
        }
        let Some(roots) = asset_roots(config) else {
            log::warn!("pet: reload cannot locate assets; keeping current instances");
            return;
        };
        let merged = match config::read_all_config(&roots, true) {
            Ok(merged) => merged,
            Err(reason) => {
                log::warn!("pet: reload cannot read dsh-pet configuration: {reason}");
                return;
            }
        };
        let automation_silent = merged
            .entries
            .first()
            .is_some_and(|(_, entry)| entry.automation_silent);
        let balance_interval = balance_interval_from_merged(&merged);
        let flattened = select_pets(config::flatten_pets(&merged), &config.pet.selected);
        let layer = layer(&config.pet.layer);
        let layer_name = if layer == Layer::Top {
            "top"
        } else {
            "overlay"
        };
        let specs = resolve_instance_specs(flattened, &roots);
        if specs.is_empty() {
            log::warn!("pet: reload found no usable instance; keeping current instances");
            return;
        }
        let screen = self.screen.get();
        let instances = build_instances(self, specs, config, &roots, layer, layer_name, screen);
        if instances.is_empty() {
            log::warn!("pet: reload could not start any instance; keeping current instances");
            return;
        }
        self.layer_name.set(layer_name);
        *self.roots.borrow_mut() = roots;
        self.done_toast_secs.set(config.widget.done_toast_secs);
        *self.config_path.borrow_mut() = crate::config::config_path().ok();
        self.balance_interval_secs.set(balance_interval);
        self.apply_balance_config(config);
        let count = instances.len();
        let old = self.instances.replace(instances);
        drop(old);
        let monitors = displays::enumerate_monitors();
        *self.monitor_rects.borrow_mut() = monitor_rects_or_fallback(&monitors, screen);
        *self.walk_space.borrow_mut() = walk_space_for(&self.monitor_rects.borrow());
        *self.monitors.borrow_mut() = monitors;
        *self.work_machine.borrow_mut() = WorkStatusMachine::new(automation_silent);
        *self.work_snapshot.borrow_mut() = WorkStatusSnapshot::default();
        self.work_pace.replace(WorkPace::default());
        self.shown_work_target.borrow_mut().take();
        self.work_tick.set(self.work_tick.get().wrapping_add(1));
        self.last_motion.set(Some(Instant::now()));
        log::info!("pet: reloaded {count} instance(s), layer={layer_name}");
    }

    /// `--status` 的桌宠摘要：实例列表、素材根、层、输入区、睡觉阶段与工作状态模式。
    pub fn describe(&self) -> String {
        let instances = self.instances.borrow().clone();
        let screen = self.screen.get();
        let roots = self.roots.borrow();
        let work_mode = self.work_machine.borrow().mode();
        let work_state = self.work_snapshot.borrow().state;
        let balance_state = if !self.balance_enabled.get() {
            "off".to_owned()
        } else if self.balance_in_flight.get() {
            "querying".to_owned()
        } else {
            self.balance_reading.borrow().as_ref().map_or_else(
                || "none".to_owned(),
                |reading| format!("remaining={:.1} tier={}", reading.remaining, reading.tier()),
            )
        };
        let header = format!(
            "pet: instances={} layer={} screen={}x{} package_assets={} user_root={} work_mode={} work_state={} balance={}",
            instances.len(),
            self.layer_name.get(),
            screen.0,
            screen.1,
            roots.package_root.display(),
            roots.user_root.display(),
            work_mode,
            work_state.map_or("idle", WorkState::as_str),
            balance_state
        );
        let mut lines = vec![header];
        for instance in instances {
            lines.push(format!("pet: {}", instance.describe()));
        }
        lines.join("\n")
    }

    /// 世界统一帧时钟：取帧、首帧就绪、ended、走位插值、拖拽/飞行/碰撞、挤压倾斜与气泡定时器。
    pub fn tick(self: &Rc<Self>, now: Instant) {
        let outputs = self.work_machine.borrow_mut().poll(now, &NoActivityProbe);
        self.handle_watch_outputs(outputs, now);
        self.tick_bot_work_rotation(now);
        let due = {
            let pace = self.work_pace.borrow();
            pace.pending && pace.ready(now)
        };
        if due {
            self.dispatch_work_snapshot(now);
        }
        self.tick_balance(now);
        let instances = self.instances.borrow().clone();
        for instance in &instances {
            instance.tick_frames(now);
        }
        self.step_motion(now, &instances);
    }

    fn apply_lines(config: &Config) {
        if lines::load(&config.pet.lines_file).is_err() {
            log::warn!("pet: cannot load the selected line pack; keeping the previous one");
        }
    }

    /// 配置热重载时重新应用台词与额度设置。
    pub fn apply_balance_config(&self, config: &Config) {
        Self::apply_lines(config);
        let enabled = config.pet.balance_enabled;
        let url = balance::resolved_magpie_url(&config.pet.magpie_url);
        self.magpie_url_explicit
            .set(!config.pet.magpie_url.trim().is_empty());
        if *self.magpie_url.borrow() != url
            || *self.quota_rules.borrow() != config.pet.quota
            || self.balance_enabled.get() != enabled
        {
            self.magpie_url.replace(url);
            self.quota_rules.replace(config.pet.quota.clone());
            self.quota_tracker.replace(quota::Tracker::default());
            self.quota_generation
                .set(self.quota_generation.get().wrapping_add(1));
            self.balance_last_query.set(None);
            self.balance_manual_pending.set(false);
            self.balance_reading.borrow_mut().take();
            for pet in self.instances.borrow().iter() {
                pet.bubble_state.borrow_mut().clear_balance();
            }
        }
        self.balance_enabled.set(enabled);
    }

    fn tick_balance(self: &Rc<Self>, now: Instant) {
        let any_balance_enabled = self
            .instances
            .borrow()
            .iter()
            .any(|instance| instance.config.balance_enabled);
        let elapsed_since_start = now
            .saturating_duration_since(self.balance_started_at.get())
            .as_secs_f64();
        let elapsed_since_last = self
            .balance_last_query
            .get()
            .map(|last| now.saturating_duration_since(last).as_secs_f64());
        if balance::should_query_periodic(
            self.balance_enabled.get(),
            any_balance_enabled,
            self.balance_in_flight.get(),
            self.balance_interval_secs.get(),
            elapsed_since_start,
            elapsed_since_last,
        ) {
            self.request_balance_query(false, now);
        }
    }

    fn request_balance_query(self: &Rc<Self>, manual: bool, now: Instant) {
        if !self.balance_enabled.get() {
            return;
        }
        if self.balance_in_flight.get() {
            if manual {
                self.balance_manual_pending.set(true);
            }
            return;
        }
        let base = self.magpie_url.borrow().clone();
        let source = self.quota_rules.borrow().source.clone();
        self.balance_last_query.set(Some(now));
        #[cfg(test)]
        if source == quota::SOURCE_USAGEBAR
            || (base == balance::DEFAULT_MAGPIE_URL && !self.magpie_url_explicit.get())
        {
            return;
        }
        let generation = self.quota_generation.get();
        let (sender, receiver) = async_channel::bounded(1);
        if std::thread::Builder::new()
            .name("pet-balance".to_owned())
            .spawn(move || {
                let _ = sender.send_blocking(quota::fetch(&source, &base));
            })
            .is_err()
        {
            log::warn!("pet: cannot start the balance query thread");
            return;
        }
        self.balance_in_flight.set(true);
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = receiver.recv().await.unwrap_or(None);
            let Some(world) = weak.upgrade() else {
                return;
            };
            world.balance_in_flight.set(false);
            let pending = world.balance_manual_pending.replace(false);
            // 改选来源或套餐后，旧请求不能回填新基线。
            if generation != world.quota_generation.get() {
                if pending {
                    world.request_balance_query(true, Instant::now());
                }
                return;
            }
            world.on_balance_result(result, manual || pending, Instant::now());
        });
    }

    fn on_balance_result(&self, result: Option<Vec<quota::Reading>>, manual: bool, now: Instant) {
        if !self.balance_enabled.get() {
            return;
        }
        let rules = self.quota_rules.borrow();
        let rows = result.as_deref().unwrap_or_default();
        let selected = quota::select(rows, &rules.display).filter(|row| !row.stale);
        self.balance_reading
            .replace(selected.map(BalanceReading::from));
        // 手查与定时刷新共用基线，但手查只回答选中的目标，不把另一套餐当答案。
        let alert = self.quota_tracker.borrow_mut().observe(rows, &rules);
        let (row, scene, threshold) = if manual {
            let Some(row) = selected else {
                return;
            };
            (row, "balance.query", None)
        } else {
            let Some(alert) = alert.as_ref() else {
                return;
            };
            (&alert.reading, alert.scene, alert.threshold)
        };
        let reading = BalanceReading::from(row);
        let Some(text) = reading.line(scene, &rules.source, threshold) else {
            return;
        };
        for instance in self.instances.borrow().iter() {
            if (manual || instance.config.balance_enabled)
                && instance.show_balance_reading(&reading, &text, manual, now)
            {
                break;
            }
        }
    }

    /// 连接桥的工作状态协议入口（`BridgeEvent::Work` 原样转来）。
    pub fn on_work_msg(&self, msg: &WorkStreamMsg) {
        let now = Instant::now();
        let outputs = match msg {
            WorkStreamMsg::Ready { session_id } => {
                log::debug!("pet: work observe ready for {session_id}");
                Vec::new()
            }
            WorkStreamMsg::Closed { session_id, error } => {
                log::debug!(
                    "pet: work observe closed for {session_id}: {:?}",
                    error
                        .as_deref()
                        .map(|text| crate::security::redact_text(&truncate_text(text)))
                );
                self.work_machine
                    .borrow_mut()
                    .on_input(WatchInput::SessionClosed {
                        session_id: session_id.clone(),
                        now,
                    })
            }
            WorkStreamMsg::Fallback { reason } => {
                log::warn!(
                    "pet: observe stream unavailable, switching to four-state fallback: {}",
                    crate::security::redact_text(&truncate_text(reason))
                );
                self.work_machine
                    .borrow_mut()
                    .on_input(WatchInput::EnterFallback)
            }
            WorkStreamMsg::Event(event) => {
                log::debug!(
                    "pet: work event session={} type={} seq={}",
                    truncate_text(&event.session_id),
                    truncate_text(&event.event_type),
                    event.seq
                );
                let meta = event.meta.clone();
                self.work_machine.borrow_mut().on_input(WatchInput::Work {
                    meta,
                    event: event.clone(),
                    now,
                })
            }
            WorkStreamMsg::FallbackUpdate { meta, update } => {
                match update {
                    FallbackUpdate::State {
                        session_id,
                        state,
                        seq,
                    } => log::debug!(
                        "pet: fallback update session={} state={} seq={seq}",
                        truncate_text(session_id),
                        state.as_str()
                    ),
                    FallbackUpdate::Clear { session_id } => {
                        log::debug!("pet: fallback clear session={}", truncate_text(session_id))
                    }
                }
                self.work_machine
                    .borrow_mut()
                    .on_input(WatchInput::Fallback {
                        meta: meta.clone(),
                        update: update.clone(),
                        now,
                    })
            }
        };
        self.handle_watch_outputs(outputs, now);
    }

    fn handle_watch_outputs(&self, outputs: Vec<WatchOutput>, now: Instant) {
        for output in outputs {
            match output {
                WatchOutput::Publish(snapshot) => {
                    if snapshot.state.is_none() && self.bot_work_active.get() {
                        continue;
                    }
                    if snapshot.state.is_some() {
                        self.clear_bot_work_tracker();
                    }
                    *self.work_snapshot.borrow_mut() = snapshot;
                    self.work_tick.set(self.work_tick.get().wrapping_add(1));
                    self.dispatch_work_snapshot(now);
                }
                WatchOutput::RequestActivityCheck {
                    session_id,
                    generation,
                } => {
                    let running = NoActivityProbe
                        .has_running_work(&session_id)
                        .unwrap_or(false);
                    let more =
                        self.work_machine
                            .borrow_mut()
                            .on_input(WatchInput::ActivityChecked {
                                session_id,
                                generation,
                                running,
                                now,
                            });
                    self.handle_watch_outputs(more, now);
                }
                WatchOutput::FallbackReset => {
                    if self.bot_work_active.get() {
                        continue;
                    }
                    *self.work_snapshot.borrow_mut() = WorkStatusSnapshot::default();
                    self.work_tick.set(self.work_tick.get().wrapping_add(1));
                    self.dispatch_work_snapshot(now);
                }
            }
        }
    }

    fn dispatch_work_snapshot(&self, now: Instant) {
        let snapshot = self.work_snapshot.borrow().clone();
        if !self.work_pace.borrow_mut().present(&snapshot, now) {
            return;
        }
        // 点击必须指向屏幕上那一句所属的会话，而不是刚收到、尚未显示的事件。
        self.shown_work_target
            .replace(self.bot_work_target.borrow().clone());
        let tick = self.work_tick.get();
        let instances = self.instances.borrow().clone();
        for instance in instances {
            instance.consume_work_status(&snapshot, tick, now);
        }
    }

    fn reset_work_for_connection(&self) {
        let now = Instant::now();
        let outputs = self
            .work_machine
            .borrow_mut()
            .on_input(WatchInput::Disconnected);
        self.handle_watch_outputs(outputs, now);
    }

    fn step_motion_now(self: &Rc<Self>, now: Instant) {
        let instances = self.instances.borrow().clone();
        self.step_motion(now, &instances);
    }

    fn step_motion(&self, now: Instant, instances: &[Rc<PetInstance>]) {
        if instances.is_empty() {
            return;
        }
        // 无活动（拖拽/飞行/走位/挤压/倾斜/朝向变化）时不推进任何物理或视觉帧。
        if !instances
            .iter()
            .any(|instance| instance.has_active_motion(now))
        {
            self.last_motion.set(None);
            return;
        }
        let dt = self
            .last_motion
            .get()
            .map(|last| now.saturating_duration_since(last).as_secs_f64())
            .unwrap_or(0.0)
            .clamp(0.0, 0.05);
        self.last_motion.set(Some(now));
        for instance in instances {
            instance.step_drag_follow(now, dt);
        }
        let mut any_flight = false;
        let steps: Vec<Option<FlightStep>> = instances
            .iter()
            .map(|instance| {
                let step = instance.integrate_flight(dt);
                if step.is_some() {
                    any_flight = true;
                }
                step
            })
            .collect();
        if any_flight {
            for (index, step) in steps.iter().enumerate() {
                if let Some(step) = step {
                    if let Some(hit) = step.impact {
                        log::debug!(
                            "pet[{}]: edge impact {:?} at {:.0}",
                            instances[index].config.id,
                            hit.edge,
                            hit.speed
                        );
                        instances[index].play_impact_at(hit.speed, now);
                    }
                }
            }
            let mut arena = CollisionArena::new();
            for (index, instance) in instances.iter().enumerate() {
                let body = if let Some(step) = &steps[index] {
                    CollisionBody {
                        pet_id: instance.config.id.clone(),
                        x: step.box_pos.0,
                        y: step.box_pos.1,
                        vx: step.velocity.0,
                        vy: step.velocity.1,
                        size: instance.config.size,
                        flying: true,
                        collision_enabled: instance.config.entry.physics.pet_collision,
                        disturbed: false,
                    }
                } else {
                    let box_pos = instance.motion.box_pos.get();
                    CollisionBody {
                        pet_id: instance.config.id.clone(),
                        x: box_pos.0,
                        y: box_pos.1,
                        vx: 0.0,
                        vy: 0.0,
                        size: instance.config.size,
                        flying: false,
                        collision_enabled: false,
                        disturbed: false,
                    }
                };
                arena.bodies.push(body);
            }
            let pet_events = resolve_collisions(&mut arena, now);
            for (index, step) in steps.into_iter().enumerate() {
                let Some(mut step) = step else {
                    continue;
                };
                let instance = &instances[index];
                if let Some(body) = arena.find(&instance.config.id) {
                    if body.disturbed {
                        step.disturbed = true;
                        step.box_pos = (body.x, body.y);
                        step.velocity = (body.vx, body.vy);
                        let mut flight = instance.motion.flight.borrow_mut();
                        if flight.is_flying() {
                            flight.apply_state(ThrowState {
                                x: body.x,
                                y: body.y,
                                vx: body.vx,
                                vy: body.vy,
                            });
                        }
                    }
                }
                instance.finish_flight_step(now, step);
            }
            for event in pet_events {
                if let Some(instance) = instances
                    .iter()
                    .find(|instance| instance.config.id == event.pet_id)
                {
                    instance.play_impact_at(event.speed, now);
                }
                if let (Some(victim_id), Some(velocity)) =
                    (event.victim.as_deref(), event.victim_velocity)
                {
                    if let Some(victim) = instances
                        .iter()
                        .find(|instance| instance.config.id == victim_id)
                    {
                        victim.fly_victim(velocity, now);
                    }
                }
            }
        }
        for instance in instances {
            instance.step_visual(now, dt);
        }
    }

    /// 主实例的 body 包围盒 `(x, y, w, h)`：快捷输入面板与提醒条的锚点。
    fn primary_body_rect(&self) -> (i32, i32, i32, i32) {
        let instances = self.instances.borrow();
        let Some(instance) = instances.first() else {
            return (0, 0, 1, 1);
        };
        let layout = instance.layout.borrow();
        (
            layout.body_box.0.round() as i32,
            layout.body_box.1.round() as i32,
            layout.body_size.0.round().max(1.0) as i32,
            layout.body_size.1.round().max(1.0) as i32,
        )
    }

    /// 主实例的提醒条锚点：计入上移后的对话气泡净空，避免提醒条压住气泡。
    fn primary_toast_anchor_rect(&self) -> (i32, i32, i32, i32) {
        let instances = self.instances.borrow();
        let Some(instance) = instances.first() else {
            return (0, 0, 1, 1);
        };
        let layout = instance.layout.borrow();
        let area = instance.bound_area.get();
        let body = (
            layout.body_box.0.round() as i32,
            layout.body_box.1.round() as i32,
            layout.body_size.0.round().max(1.0) as i32,
            layout.body_size.1.round().max(1.0) as i32,
        );
        let bubble = instance
            .bubble_rect
            .get()
            .map(|(x, y, w, h)| (x + area.x.round() as i32, y + area.y.round() as i32, w, h));
        toast_anchor_for(body, bubble)
    }

    fn save_position_on_monitor(&self, pet_id: &str, monitor: Option<&str>, x: i32, y: i32) {
        let Some(path) = self.config_path.borrow().clone() else {
            log::warn!("pet[{pet_id}]: cannot persist position: configuration path unavailable");
            return;
        };
        let px = x.clamp(-32768, 32768);
        let py = y.clamp(-32768, 32768);
        let result = match monitor {
            Some(key) => {
                crate::config::save_pet_position_on_monitor(&path, pet_id, Some(key), px, py)
            }
            None => crate::config::save_pet_position(&path, pet_id, px, py),
        };
        match result {
            Ok(()) => {
                log::debug!("pet[{pet_id}]: position saved on {monitor:?} at local ({px}, {py})")
            }
            Err(error) => log::warn!("pet[{pet_id}]: position cannot be saved: {error}"),
        }
    }

    /// 显示器热插拔/顺序/几何变化：更新多屏区域与漫游/抛掷空间，迁移受影响实例并持久化；
    /// 全拔出时不丢实例，新屏接入后通过同一入口恢复绑定。
    fn handle_monitors_changed(&self, infos: &[MonitorInfo]) {
        if infos.is_empty() {
            log::info!("pet: all monitors temporarily removed; keeping pet instances alive");
            for instance in self.instances.borrow().iter() {
                if instance.motion.drag.borrow_mut().cancel_drag() {
                    log::info!(
                        "pet[{}]: cancelled active drag on monitor removal",
                        instance.config.id
                    );
                }
            }
            return;
        }

        let fallback_screen = self.screen.get();
        let new_rects = monitor_rects_or_fallback(infos, fallback_screen);
        let new_entries: Vec<gd::MonitorArea> = infos.iter().map(MonitorInfo::area_entry).collect();
        *self.monitors.borrow_mut() = infos.to_vec();
        *self.monitor_rects.borrow_mut() = new_rects.clone();
        *self.walk_space.borrow_mut() = walk_space_for(&new_rects);
        self.screen.set((infos[0].geometry.2, infos[0].geometry.3));

        for instance in self.instances.borrow().iter() {
            if instance.motion.drag.borrow_mut().cancel_drag() {
                log::info!(
                    "pet[{}]: cancelled active drag for monitor migration",
                    instance.config.id
                );
            }
            let old_area = instance.bound_area.get();
            let body_global = instance.motion.box_pos.get();
            let current_key = instance.monitor_key.borrow().clone();
            let Some((target_index, next_body)) = gd::relocate_body_on_hotplug(
                &new_entries,
                current_key.as_deref(),
                (old_area.x, old_area.y),
                body_global,
                instance.config.size,
            ) else {
                continue;
            };

            instance.bind_monitor_index(target_index);
            instance.set_body_box(next_body.0, next_body.1);
            let layout = instance.layout.borrow().clone();
            instance.apply_layout_to_window(&layout);
            instance.layout_dirty.set(false);

            // 抛掷中热插拔：更新空间并停稳迁移到存活屏，避免旧坐标把窗口拉回不可见区。
            let space = physics::throw_space(
                &new_rects,
                None,
                instance.config.size,
                instance.metrics().side_allow,
            );
            let mut flight = instance.motion.flight.borrow_mut();
            flight.update_space(&space);
            if flight.is_flying() {
                flight.stop();
            }
            drop(flight);
            instance.motion.velocity.set((0.0, 0.0));
            instance.motion.tilt.borrow_mut().rest_at(Instant::now());

            instance.sync_spill();
            instance.save_current_position();
        }
        log::info!(
            "pet: monitors changed ({} active), relocated {} instance(s)",
            infos.len(),
            self.instances.borrow().len()
        );
    }

    fn clear_position(&self, pet_id: &str) {
        let Some(path) = self.config_path.borrow().clone() else {
            log::warn!("pet[{pet_id}]: cannot clear position: configuration path unavailable");
            return;
        };
        match crate::config::clear_pet_position(&path, pet_id) {
            Ok(()) => log::debug!("pet[{pet_id}]: position cleared"),
            Err(error) => log::warn!("pet[{pet_id}]: position cannot be cleared: {error}"),
        }
    }

    fn ensure_prompt_host(self: &Rc<Self>) -> Rc<crate::widget::PromptHost> {
        if let Some(host) = self.prompt_host.borrow().as_ref() {
            return Rc::clone(host);
        }
        let weak = Rc::downgrade(self);
        let anchor = Rc::new(move || {
            weak.upgrade()
                .map_or((0, 0, 1, 1), |world| world.primary_body_rect())
        });
        let host = crate::widget::PromptHost::new(&self.application, self.actions.clone(), anchor);
        *self.prompt_host.borrow_mut() = Some(Rc::clone(&host));
        host
    }

    fn ensure_toast_host(self: &Rc<Self>) -> Rc<crate::widget::ToastHost> {
        if let Some(host) = self.toast_host.borrow().as_ref() {
            return Rc::clone(host);
        }
        let weak = Rc::downgrade(self);
        let anchor = Rc::new(move || {
            weak.upgrade()
                .map_or((0, 0, 1, 1), |world| world.primary_toast_anchor_rect())
        });
        let host = crate::widget::ToastHost::new(&self.application, self.actions.clone(), anchor);
        *self.toast_host.borrow_mut() = Some(Rc::clone(&host));
        host
    }

    /// `--toggle-prompt` 与菜单「快捷输入」：展开/收起共享 PromptPanel。
    pub fn toggle_prompt(self: &Rc<Self>) {
        let host = self.ensure_prompt_host();
        host.toggle();
    }

    /// 文件拖入角色命中区（或测试探针）：打开面板并附带路径。
    pub(crate) fn show_prompt_with_paths(self: &Rc<Self>, paths: Vec<PathBuf>) {
        let host = self.ensure_prompt_host();
        host.show_with_paths(paths);
    }

    pub(crate) fn show_prompt_with_text(self: &Rc<Self>, text: &str) {
        let host = self.ensure_prompt_host();
        host.show_with_text(text);
    }

    pub(crate) fn open_big_bang(self: &Rc<Self>, text: String) {
        let host = self.ensure_prompt_host();
        host.open_big_bang(text);
    }

    pub(crate) fn open_big_bang_from_selection(self: &Rc<Self>) {
        let host = self.ensure_prompt_host();
        host.open_big_bang_from_selection();
    }

    pub(crate) fn on_prompt_submitted(&self) {
        if let Some(host) = self.prompt_host.borrow().as_ref() {
            host.on_prompt_submitted();
        }
    }

    pub(crate) fn on_prompt_failed(&self, reason: &str) {
        if let Some(host) = self.prompt_host.borrow().as_ref() {
            host.on_prompt_failed(reason);
        }
    }

    /// 会话提醒条：pet 模式下仍需在 `NeedsInput/Error/Done` 时弹出并点击直达会话。
    pub fn on_session_event(self: &Rc<Self>, event: &SessionEvent) {
        let host = self.ensure_toast_host();
        host.on_session_event(event, self.done_toast_secs.get());
    }

    /// 连接桥事件统一入口（Status/Session/Work/Prompt*）。
    pub fn on_bridge_event(self: &Rc<Self>, event: &BridgeEvent) {
        match event {
            BridgeEvent::Status(BridgeStatus::Connected) => {
                if let Some(host) = self.toast_host.borrow().as_ref() {
                    host.dismiss_backend(BackendId::Dsh);
                }
                // 新连接重置工作状态与时序模式（observe 重新尝试）。
                self.reset_work_for_connection();
            }
            BridgeEvent::Status(BridgeStatus::Connecting { attempt }) if *attempt > 0 => {
                self.reset_work_for_connection();
            }
            BridgeEvent::Status(BridgeStatus::Failed(_) | BridgeStatus::NeedsSetup(_)) => {
                self.reset_work_for_connection();
            }
            BridgeEvent::Status(_) => {}
            BridgeEvent::Session(session) => self.on_session_event(session),
            BridgeEvent::PromptSubmitted { .. } => self.on_prompt_submitted(),
            BridgeEvent::PromptFailed { error } => {
                let reason = error.render(i18n::active());
                self.on_prompt_failed(&reason);
            }
            BridgeEvent::Work(msg) => self.on_work_msg(msg),
        }
    }

    /// 统一 `BotEvent` 入口：跨后端状态驱动工作态动画、人性化台词轮询与表情/低语联动。
    pub fn on_bot_event(self: &Rc<Self>, event: &BotEvent) {
        match event {
            BotEvent::StatusChanged { .. } => self.on_bot_status(event),
            BotEvent::StreamDelta {
                backend,
                run_id,
                conversation_id,
                ..
            } if is_workspace_stream_delta(*backend, run_id, conversation_id.as_deref()) => {
                // DSH Workspace 已由 BridgeEvent 驱动工作状态；只忽略其 adapter 镜像。
            }
            BotEvent::StreamDelta {
                backend,
                run_id,
                conversation_id,
                ..
            } => {
                // 不把原始流式回复、文件路径或工具 JSON 倒进桌宠气泡；
                // 若连接中途才收到增量流且尚未点亮工作态，则柔和切入工作动画并轮询人性化台词。
                let session = conversation_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .unwrap_or(run_id);
                if self.bot_work_active.get()
                    && self
                        .bot_work_state
                        .get()
                        .is_some_and(|s| s == WorkState::Waiting || s.is_terminal())
                {
                    return;
                }
                let target = conversation_id.as_ref().map_or_else(
                    || crate::window_router::BackendWindowTarget::main(*backend),
                    |conversation_id| {
                        crate::window_router::BackendWindowTarget::conversation(
                            *backend,
                            conversation_id.clone(),
                        )
                    },
                );
                let republish = crate::backend_runtime::should_republish_bot_work_from_stream(
                    self.bot_work_active.get(),
                    self.bot_work_session.borrow().as_deref(),
                    session,
                );
                if republish {
                    let now = Instant::now();
                    self.publish_bot_work_phrase(
                        WorkState::Working,
                        Some(session),
                        Some(target),
                        now,
                    );
                }
            }
            BotEvent::PetDirective(action) => self.apply_pet_action(action),
            BotEvent::ActionRequired(_) => {}
        }
    }

    /// `BotEvent::StatusChanged`：驱动工作态动画（Alma 等统一事件）、人性化台词轮询与提醒条。
    fn on_bot_status(self: &Rc<Self>, event: &BotEvent) {
        let BotEvent::StatusChanged {
            backend,
            bot_id,
            state,
            summary,
            title,
            task,
            progress,
        } = event
        else {
            return;
        };
        let (backend, bot_id, state) = (*backend, bot_id.as_str(), *state);
        let (title, task) = (title.as_deref(), task.as_deref());
        let now = Instant::now();
        let host = self.ensure_toast_host();
        let key = crate::widget::bot_notice_key(backend, bot_id);
        if state == BotRunState::Idle {
            host.dismiss(&key);
            if self
                .bot_work_target
                .borrow()
                .as_ref()
                .is_some_and(|target| {
                    target.backend == backend
                        && (target.bot_id.as_deref() == Some(bot_id)
                            || target.conversation_id.as_deref() == Some(bot_id))
                })
            {
                self.reset_bot_work_status(now);
            }
            return;
        }
        let bot = crate::backend_runtime::EventBot::lookup(backend, bot_id).with_title(title);
        let conversation_id = bot.conversation();
        if let Some(notice) = crate::widget::toast_notice_from_bot(
            backend,
            &bot.name(),
            bot_id,
            conversation_id.as_deref(),
            state,
            summary,
            self.done_toast_secs.get(),
        ) {
            host.show_bot_notice(&notice);
        }
        let current = self.bot_work_state.get();
        let Some(next_state) =
            crate::backend_runtime::bot_event_work_state(state, summary, current)
        else {
            self.reset_bot_work_status(now);
            return;
        };
        // 别的会话正在等待/终态时，低优先级的工作态事件不能把它挤掉（也不闪回）；
        // 跨会话高频消息只在优先级更高或同一会话时才允许更新气泡。
        let session = conversation_id.as_deref().unwrap_or(bot_id);
        let target = crate::window_router::BackendWindowTarget::bot(
            backend,
            bot_id.to_owned(),
            conversation_id.clone(),
        );
        let current_session = self.bot_work_session.borrow().clone();
        let other_session = current_session
            .as_deref()
            .is_some_and(|current| current != session)
            || self
                .bot_work_target
                .borrow()
                .as_ref()
                .is_some_and(|old| old.backend != backend);
        if crate::backend_runtime::should_ignore_bot_work_update(
            self.bot_work_active.get(),
            current,
            other_session,
            next_state,
        ) {
            return;
        }
        // 清单有自己的更新频率：相同档位立即更新计数，不能被台词的六秒节流吞掉。
        if other_session || next_state.is_terminal() {
            self.work_progress.borrow_mut().take();
        }
        if let Some(list) = progress.as_ref().filter(|_| !next_state.is_terminal()) {
            *self.work_progress.borrow_mut() =
                (!list.is_empty()).then(|| (session.to_owned(), list.clone()));
        }
        // 同处于进行中且距上次换句不足轮换间隔时只跟随档位动画，保持当前台词稳定，
        // 避免高频事件（档位切换、重复状态）把气泡闪成走马灯。
        let target_changed = self.bot_work_target.borrow().as_ref() != Some(&target);
        let within_interval = self
            .bot_phrase_rotated_at
            .get()
            .is_some_and(|prev| now.duration_since(prev) < BOT_WORK_ROTATE_INTERVAL);
        let task = task.map(str::trim).filter(|task| !task.is_empty());
        // 事件自带工具摘要时：先把任务文案落到当前档位（同档位换工具也更新文字），
        // 台词轮换让位给具体工具文案，等下一次抽台词再恢复。
        if let Some(task) = task {
            if self.bot_work_task.borrow().as_deref() != Some(task)
                || current != Some(next_state)
                || target_changed
            {
                self.publish_bot_work_task(
                    next_state,
                    task,
                    Some(session),
                    Some(target.clone()),
                    now,
                );
                return;
            }
        }
        if crate::backend_runtime::should_keep_bot_work_phrase(
            self.bot_work_active.get(),
            current,
            next_state,
            target_changed,
            within_interval,
        ) {
            self.update_bot_work_state(next_state, now);
            // 台词保持不动，但点击目标跟随当前会话，避免高亮旧会话。
            if other_session {
                *self.bot_work_target.borrow_mut() = Some(target);
                *self.bot_work_session.borrow_mut() = Some(session.to_owned());
            }
            return;
        }
        self.publish_bot_work_phrase(next_state, Some(session), Some(target), now);
    }

    /// 仅切换工作档位（动画），保留当前气泡台词与轮换计时。
    fn update_bot_work_state(&self, work_state: WorkState, now: Instant) {
        let progress = self.attached_progress(self.bot_work_session.borrow().as_deref());
        if self.bot_work_state.get() == Some(work_state)
            && self.work_snapshot.borrow().progress == progress
        {
            return;
        }
        self.bot_work_state.set(Some(work_state));
        self.work_snapshot.borrow_mut().state = Some(work_state);
        self.work_snapshot.borrow_mut().progress = progress;
        self.work_tick.set(self.work_tick.get().wrapping_add(1));
        self.dispatch_work_snapshot(now);
    }

    fn publish_bot_work_phrase(
        &self,
        work_state: WorkState,
        session_id: Option<&str>,
        target: Option<crate::window_router::BackendWindowTarget>,
        now: Instant,
    ) {
        let pack_texts = self
            .instances
            .borrow()
            .first()
            .map(|instance| instance.config.entry.work_status_texts.clone())
            .unwrap_or_default();
        let prev = self.bot_last_phrase.borrow().clone();
        let cursor = self.bot_phrase_cursor.get();
        let phrase = crate::backend_runtime::next_rotating_work_phrase(
            work_state,
            &pack_texts,
            prev.as_deref(),
            cursor,
        );
        self.bot_phrase_cursor.set(cursor.wrapping_add(1));
        self.bot_phrase_rotated_at.set(Some(now));
        *self.bot_last_phrase.borrow_mut() = Some(phrase.clone());
        *self.bot_work_task.borrow_mut() = None;
        self.bot_work_active.set(true);
        self.bot_work_state.set(Some(work_state));
        if let Some(target) = target {
            *self.bot_work_target.borrow_mut() = Some(target);
        }
        if let Some(id) = session_id {
            *self.bot_work_session.borrow_mut() = Some(id.to_owned());
        }
        let session = self.bot_work_session.borrow().clone();
        let progress = self.attached_progress(session.as_deref());
        *self.work_snapshot.borrow_mut() = WorkStatusSnapshot {
            state: Some(work_state),
            task: Some(phrase),
            session_id: session,
            progress,
            ts: 0,
        };
        self.work_tick.set(self.work_tick.get().wrapping_add(1));
        self.dispatch_work_snapshot(now);
    }

    fn tick_bot_work_rotation(&self, now: Instant) {
        if !self.bot_work_active.get() {
            return;
        }
        let Some(state) = self.bot_work_state.get() else {
            return;
        };
        let Some(rotated_at) = self.bot_phrase_rotated_at.get() else {
            return;
        };
        let elapsed = now.saturating_duration_since(rotated_at);
        if state.is_terminal() {
            if elapsed >= BOT_TERMINAL_HOLD {
                self.reset_bot_work_status(now);
            }
            return;
        }
        if matches!(
            state,
            WorkState::Thinking | WorkState::Working | WorkState::Result
        ) && elapsed >= BOT_WORK_ROTATE_INTERVAL
        {
            // 有工具级摘要时保持具体任务文案，不轮换气氛台词（避免每 6 秒把工具文案闪掉）。
            if self.bot_work_task.borrow().is_some() {
                return;
            }
            // 持续运行期间每 6 秒自动换一句有趣的人性化台词，思考/阶段完成后平滑并入干活态。
            let next_state = WorkState::Working;
            self.publish_bot_work_phrase(next_state, None, None, now);
        }
    }

    /// 用事件自带的工具摘要点亮/更新工作气泡：同档位也换文字，但不重抽台词、不换动画。
    fn publish_bot_work_task(
        &self,
        work_state: WorkState,
        task: &str,
        session_id: Option<&str>,
        target: Option<crate::window_router::BackendWindowTarget>,
        now: Instant,
    ) {
        *self.bot_work_task.borrow_mut() = Some(task.to_owned());
        self.bot_work_active.set(true);
        self.bot_work_state.set(Some(work_state));
        if let Some(target) = target {
            *self.bot_work_target.borrow_mut() = Some(target);
        }
        if let Some(id) = session_id {
            *self.bot_work_session.borrow_mut() = Some(id.to_owned());
        }
        let session = self.bot_work_session.borrow().clone();
        let progress = self.attached_progress(session.as_deref());
        *self.work_snapshot.borrow_mut() = WorkStatusSnapshot {
            state: Some(work_state),
            task: Some(task.to_owned()),
            session_id: session,
            progress,
            ts: 0,
        };
        self.bot_phrase_rotated_at.set(Some(now));
        self.work_tick.set(self.work_tick.get().wrapping_add(1));
        self.dispatch_work_snapshot(now);
    }

    /// 当前工作气泡所属会话的清单；会话不同或已清空时返回 `None`。
    fn attached_progress(&self, session: Option<&str>) -> Option<ProgressList> {
        let stored = self.work_progress.borrow();
        let (id, list) = stored.as_ref()?;
        (session == Some(id.as_str())).then(|| list.clone())
    }

    fn clear_bot_work_tracker(&self) {
        self.bot_work_active.set(false);
        self.bot_work_state.set(None);
        *self.bot_work_target.borrow_mut() = None;
        self.bot_phrase_rotated_at.set(None);
        *self.bot_work_session.borrow_mut() = None;
        *self.bot_work_task.borrow_mut() = None;
        *self.work_progress.borrow_mut() = None;
    }

    fn reset_bot_work_status(&self, now: Instant) {
        let was_active = self.bot_work_active.get();
        self.clear_bot_work_tracker();
        if !was_active && crate::current_config().backends.dsh.enabled {
            return;
        }
        *self.work_snapshot.borrow_mut() = WorkStatusSnapshot::default();
        self.work_tick.set(self.work_tick.get().wrapping_add(1));
        self.dispatch_work_snapshot(now);
    }

    /// `PetAction` 联动：Say/Remind 走低语气泡 + 提醒条；Emote 按五种情绪播放动画或进入睡眠。
    fn apply_pet_action(self: &Rc<Self>, action: &PetAction) {
        match action {
            PetAction::Say { text } | PetAction::Remind { text, .. } => {
                let text = crate::backend_runtime::compact_bubble_text(text, 72);
                if text.is_empty() {
                    return;
                }
                self.speak_bubble_all(&text, Some(6_000));
                let host = self.ensure_toast_host();
                let title = i18n::t("common.backend_notice_title");
                host.show_hint(&title, &text);
            }
            PetAction::Emote { name } => {
                match crate::backend_runtime::pet_reaction_behavior(name) {
                    PetReactionBehavior::Sleep => {
                        for instance in self.instances.borrow().iter() {
                            let _ = instance.request_sleep();
                        }
                    }
                    PetReactionBehavior::PlayOnce(anim) => {
                        for instance in self.instances.borrow().iter() {
                            instance.play_once_anim(&anim);
                        }
                    }
                }
            }
        }
    }

    /// 让所有桌宠实例用同一段文本弹低语气泡（不依赖素材的 whisper 动画池）。
    fn speak_bubble_all(&self, text: &str, duration: Option<u64>) {
        let instances = self.instances.borrow().clone();
        for instance in instances {
            instance.say(&LocalSay {
                text: text.to_owned(),
                image: None,
                url: None,
                duration,
                anim: Some(false),
            });
        }
    }

    /// 后端被关闭：清掉它留下的工作态与提醒条。
    pub fn on_backend_disabled(self: &Rc<Self>, backend: BackendId) {
        if self
            .bot_work_target
            .borrow()
            .as_ref()
            .is_some_and(|target| target.backend == backend)
        {
            self.reset_bot_work_status(Instant::now());
        }
        if backend == BackendId::Dsh {
            self.reset_work_for_connection();
        }
        if let Some(host) = self.toast_host.borrow().as_ref() {
            host.dismiss_backend(backend);
        }
    }

    /// 驱动协议 `notify`：只走现有提醒条（Toast），不发系统通知、不弹气泡。
    pub fn show_toast(self: &Rc<Self>, title: &str, text: &str) -> bool {
        if self.instances.borrow().is_empty() {
            return false;
        }
        let host = self.ensure_toast_host();
        host.show_hint(title, text);
        true
    }

    /// 跨后端提示（Alma 激活结果等）：桌宠气泡低语 + 提醒条诚实话语。
    pub fn announce(self: &Rc<Self>, text: &str) -> bool {
        self.speak_bubble_all(text, Some(8_000));
        let host = self.ensure_toast_host();
        let title = i18n::t("common.backend_notice_title");
        host.show_hint(&title, text);
        true
    }

    /// 本地 `say` 入口（等价宿主 `pets.<id>.say` 叶子）：说话气泡 + 可选 whisper 动画。
    pub fn say(&self, pet_id: &str, say: &LocalSay) -> bool {
        let Some(instance) = self.find(pet_id) else {
            log::warn!("pet: say for unknown pet id {pet_id:?}");
            return false;
        };
        instance.say(say);
        true
    }

    /// 首次连上后的操作提示：对第一个实例说一句话，十秒后自己收起。
    pub fn announce_widget_hint(&self, text: &str) -> bool {
        let Some(instance) = self.instances.borrow().first().cloned() else {
            return false;
        };
        self.say(
            &instance.config.id,
            &LocalSay {
                text: text.to_owned(),
                image: None,
                url: None,
                duration: Some(10_000),
                anim: None,
            },
        )
    }

    /// 内部气泡点击入口（真机测试与 GTK 气泡手势共用同一路径）。
    pub fn click_bubble_at(&self, pet_id: &str, now: Instant) -> bool {
        let Some(instance) = self.find(pet_id) else {
            return false;
        };
        instance.click_bubble_at(now)
    }

    /// 配置热重载时同步提醒条完成停留秒数。
    pub fn set_done_toast_secs(&self, secs: u64) {
        self.done_toast_secs.set(secs);
    }

    /// 配置热重载时同步长按拖动阈值。
    pub fn set_long_press_ms(&self, ms: u64) {
        for instance in self.instances.borrow().iter() {
            instance.motion.drag.borrow_mut().set_long_press_ms(ms);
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

    /// 驱动协议：第一只桌宠的 id（没有实例时为 `None`）。
    pub fn first_pet_id(&self) -> Option<String> {
        self.instances
            .borrow()
            .first()
            .map(|instance| instance.config.id.clone())
    }

    /// 驱动协议：点播一段动画；`once=false` 时把它当作新的常驻动画。
    /// 素材包里没有这段动画时如实返回 [`PetAnimOutcome::UnknownAnimation`]，不假装成功。
    /// 显式同名动画优先；没有英文别名的角色包按已有语义池选片。
    pub fn reaction_clip(&self, pet_id: &str, reaction: &str) -> Option<String> {
        let pet = self.find(pet_id)?;
        if pet.has_animation(reaction) {
            return Some(reaction.to_owned());
        }
        let animations = &pet.config.entry.animations;
        let mut rng = || next_random(&pet.rng_state);
        let state = match reaction {
            "alert" => WorkState::Waiting,
            "curious" => WorkState::Thinking,
            _ => WorkState::Success,
        };
        let click = || {
            pickers::pick(&animations.clicks, None, &mut || {
                next_random(&pet.rng_state)
            })
            .map(str::to_owned)
        };
        if reaction == "happy" {
            if let Some(name) = click().filter(|name| pet.has_animation(name)) {
                return Some(name);
            }
        }
        animations
            .events
            .get("workStatus")
            .and_then(|slots| slots.get(state.index()))
            .and_then(|slot| pickers::pick_slot(slot, None, &mut rng))
            .filter(|name| pet.has_animation(name))
            .or_else(|| click().filter(|name| pet.has_animation(name)))
    }

    pub fn play_anim(&self, pet_id: &str, name: &str, once: bool) -> PetAnimOutcome {
        let Some(instance) = self.find(pet_id) else {
            log::warn!("pet: play_anim for unknown pet id {pet_id:?}");
            return PetAnimOutcome::UnknownPet;
        };
        if !instance.has_animation(name) {
            log::info!("pet[{pet_id}]: animation {name:?} is unavailable in this pet pack");
            return PetAnimOutcome::UnknownAnimation;
        }
        instance.play_anim_named(name, once);
        PetAnimOutcome::Played
    }

    /// 驱动协议：把桌宠放到指定位置（按屏幕范围钳制），返回落地后的坐标。
    pub fn place_pet_at(&self, pet_id: &str, x: f64, y: f64) -> Option<(f64, f64)> {
        let instance = self.find(pet_id)?;
        instance.place_at((x, y));
        let body = instance.layout.borrow().body_box;
        Some(body)
    }

    /// 驱动协议：以给定速度把桌宠抛出去。
    pub fn throw_pet(&self, pet_id: &str, vx: f64, vy: f64) -> bool {
        let Some(instance) = self.find(pet_id) else {
            log::warn!("pet: throw_pet for unknown pet id {pet_id:?}");
            return false;
        };
        instance.fly_victim((vx, vy), Instant::now());
        true
    }

    /// 驱动协议 `state` 快照：桌宠此刻真实的工作档位（`None` 表示没在干活）。
    pub fn current_work_state(&self) -> Option<&'static str> {
        self.work_snapshot
            .borrow()
            .state
            .or_else(|| self.bot_work_state.get())
            .map(WorkState::as_str)
    }

    /// 驱动协议 `state` 快照：所有实例此刻的可见事实。
    pub fn driver_facts(&self) -> Vec<PetDriverFacts> {
        self.instances
            .borrow()
            .iter()
            .map(|instance| instance.driver_facts())
            .collect()
    }

    /// 内部点击入口（M9.2 live 测试与 M9.3 指针事件共用同一路径）。
    pub fn on_click(&self, pet_id: &str) -> bool {
        let Some(instance) = self.find(pet_id) else {
            return false;
        };
        instance.on_click();
        true
    }

    /// 内部指针事件入口（真机 live 探针与 GTK 事件共用同一路径）。
    pub fn pointer_down_at(&self, pet_id: &str, pos: (f64, f64), now: Instant) -> bool {
        let Some(instance) = self.find(pet_id) else {
            return false;
        };
        instance.pointer_down_at(PointerButton::Left, pos, now);
        true
    }

    pub fn pointer_move_at(&self, pet_id: &str, pos: (f64, f64), now: Instant) -> bool {
        let Some(instance) = self.find(pet_id) else {
            return false;
        };
        instance.pointer_move_at(pos, now);
        true
    }

    pub fn pointer_up_at(&self, pet_id: &str, pos: (f64, f64), now: Instant) -> bool {
        let Some(instance) = self.find(pet_id) else {
            return false;
        };
        instance.pointer_up_at(pos, now);
        true
    }

    pub fn click_at(&self, pet_id: &str, now: Instant) -> bool {
        let Some(instance) = self.find(pet_id) else {
            return false;
        };
        instance.on_click_at(now);
        true
    }

    /// 内部菜单动作入口：与右键菜单的 SimpleAction 激活走同一分发路径。
    pub fn run_menu_leaf(&self, pet_id: &str, leaf: &MenuLeaf) -> bool {
        let Some(instance) = self.find(pet_id) else {
            return false;
        };
        instance.handle_menu_leaf(leaf);
        true
    }

    /// 当前右键菜单树（测试与 `--status` 摘要用）。
    pub fn menu_tree_for(&self, pet_id: &str) -> Option<Vec<MenuNode>> {
        self.find(pet_id).map(|instance| instance.menu_tree())
    }

    #[cfg(test)]
    fn prompt_host_for_test(&self) -> Option<Rc<crate::widget::PromptHost>> {
        self.prompt_host.borrow().clone()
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

fn is_workspace_stream_delta(
    backend: BackendId,
    run_id: &str,
    conversation_id: Option<&str>,
) -> bool {
    backend == BackendId::Dsh && conversation_id == Some(run_id)
}

fn build_instances(
    world: &Rc<PetWorld>,
    specs: Vec<InstanceSpec>,
    config: &Config,
    roots: &PetRoots,
    layer: Layer,
    layer_name: &'static str,
    screen: (i32, i32),
) -> Vec<Rc<PetInstance>> {
    let mut instances = Vec::new();
    let base_seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |duration| duration.as_nanos() as u64);
    let weak_world = Rc::downgrade(world);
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
        let fallback_area = || Rect {
            x: 0.0,
            y: 0.0,
            width: f64::from(screen.0),
            height: f64::from(screen.1),
        };
        let fallback_anchor = || {
            gd::anchor_body_in_area(
                cfg.size,
                cfg.position.corner,
                cfg.position.margin_x,
                cfg.position.margin_y,
                fallback_area(),
            )
        };
        let initial_body = {
            let infos = world.monitors.borrow();
            let entries: Vec<gd::MonitorArea> = infos.iter().map(MonitorInfo::area_entry).collect();
            if entries.is_empty() {
                config
                    .pet
                    .positions
                    .get(&cfg.id)
                    .map_or_else(fallback_anchor, |position| {
                        (f64::from(position.x), f64::from(position.y))
                    })
            } else {
                match config.pet.positions.get(&cfg.id) {
                    Some(position) => gd::restore_pet_body(
                        position.monitor.as_deref(),
                        position.x,
                        position.y,
                        &entries,
                        cfg.size,
                    )
                    .map_or_else(fallback_anchor, |(_, g)| g),
                    None => {
                        let area = entries[0].area;
                        gd::anchor_body_in_area(
                            cfg.size,
                            cfg.position.corner,
                            cfg.position.margin_x,
                            cfg.position.margin_y,
                            area,
                        )
                    }
                }
            }
        };
        let bound_area = {
            let infos = world.monitors.borrow();
            let idx =
                gd::monitor_index_for_body(&world.monitor_rects.borrow(), initial_body, cfg.size)
                    .unwrap_or(0);
            infos.get(idx).map_or_else(
                || Rect {
                    x: 0.0,
                    y: 0.0,
                    width: f64::from(screen.0),
                    height: f64::from(screen.1),
                },
                |info| info.area(),
            )
        };
        let areas = world.monitor_rects.borrow().clone();
        let layout = layout_for_bound_area(cfg.size, initial_body, bound_area, &areas);
        let (monitor, monitor_key) = {
            let infos = world.monitors.borrow();
            let idx = gd::monitor_index_for_body(&areas, initial_body, cfg.size).unwrap_or(0);
            match infos.get(idx) {
                Some(info) => (Some(info.monitor.clone()), Some(info.key.clone())),
                None => (None, None),
            }
        };
        let seed = seed_for(&cfg.id, index, base_seed);
        let initial = InitialInstance {
            available_idles: available.into_iter().map(|(name, _)| name).collect(),
            initial_anim,
            initial_player,
            layout,
            bound_area,
            monitor_key,
            monitor,
            rng_seed: seed,
        };
        let instance = Rc::new(PetInstance::new(
            weak_world.clone(),
            cfg,
            roots.clone(),
            screen,
            layer,
            layer_name,
            initial,
        ));
        instance
            .motion
            .drag
            .borrow_mut()
            .set_long_press_ms(config.widget.long_press_ms);
        instance.install_input_region();
        instance.install_events();
        world.application.add_window(&instance.window);
        instance.window.present();
        log::info!("pet: {}", instance.describe());
        instances.push(instance);
    }
    instances
}

impl Drop for PetWorld {
    fn drop(&mut self) {
        if let Some(timer) = self.timer.borrow_mut().take() {
            timer.remove();
        }
        self.instances.borrow_mut().clear();
        self.prompt_host.borrow_mut().take();
        self.toast_host.borrow_mut().take();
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
    dragging: bool,
    flying: bool,
    tilt_deg: f64,
    velocity: (f64, f64),
    last_about: Option<String>,
    bubble_slot: BubbleSlot,
    bubble_text: Option<String>,
    bubble_visible: bool,
    bubble_clickable: bool,
    bubble_rect: Option<(i32, i32, i32, i32)>,
    work_state: Option<WorkState>,
    work_session_id: Option<String>,
    input_region_rects: Vec<(i32, i32, i32, i32)>,
}

#[cfg(test)]
impl PetInstance {
    fn snapshot(&self, now: Instant) -> PetSnapshot {
        let anim = self.anim.borrow();
        let layout = self.layout.borrow();
        let (squash_active, squash_scale) = {
            let squash = self.motion.squash.borrow();
            let scale = squash.active_scale_y(now);
            (scale.is_some(), scale)
        };
        let (bubble_slot, bubble_text, _, bubble_clickable) = self.bubble_view();
        let work_status = self.work_status.borrow().clone();
        PetSnapshot {
            id: self.config.id.clone(),
            asset_root: self.config.asset_root.clone(),
            anim: anim.current_anim.clone(),
            once: anim.once,
            seq: anim.seq,
            facing: anim.facing,
            sleep_phase: self.sleep.borrow().phase(),
            squash_active,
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
            dragging: self.motion.drag.borrow().is_dragging(),
            flying: self.motion.flight.borrow().is_flying(),
            tilt_deg: self.motion.tilt.borrow().deg(),
            velocity: self.motion.velocity.get(),
            last_about: self.last_about.borrow().clone(),
            bubble_slot,
            bubble_text,
            bubble_visible: self.bubble_box.is_visible(),
            bubble_clickable,
            bubble_rect: self.bubble_rect.get(),
            work_state: work_status.state,
            work_session_id: work_status.session_id,
            input_region_rects: self.applied_region.borrow().clone(),
        }
    }
}

/// 配置驱动的布局：桌宠窗口覆盖主输出整屏并固定不动，角色位置全部通过窗口内偏移表达。
///
/// 这样 Wayland 指针事件的局部坐标始终等于屏幕全局坐标，不依赖窗口移动后合成器何时
/// 重算局部坐标，拖动不会因窗口位移产生坐标反馈/偏移；代价是透明窗口占满一个输出。
pub fn layout_for(size: f64, body: (f64, f64), screen: (i32, i32)) -> PetLayout {
    layout_for_with_font(size, body, None, screen)
}

/// 同 [`layout_for`]，但按实例 `font` 计算气泡尺寸（字体影响气泡布局，窗口始终占满主输出）。
pub fn layout_for_with_font(
    size: f64,
    body: (f64, f64),
    _font: Option<&config::FontConfig>,
    screen: (i32, i32),
) -> PetLayout {
    let body_h = size * 9.0 / 16.0;
    let hit_body = geometry::scaled_hit_rect(size);
    let reach = geometry::reach_inset(&hit_body, size, body_h);
    let area = Rect {
        x: 0.0,
        y: 0.0,
        width: f64::from(screen.0),
        height: f64::from(screen.1),
    };
    let fit = geometry::fit_window_in_area(geometry::FitWindowInput {
        body_x: body.0,
        body_y: body.1,
        width: area.width,
        height: area.height,
        body_width: size,
        body_height: body_h,
        inset_x: 0.0,
        inset_y: 0.0,
        reach: Some(reach),
        area: Some(area),
        pin: None,
    });
    let fitted_body = (fit.x + fit.offset_x, fit.y + fit.offset_y);
    let window_pos = (0, 0);
    let body_offset = (fitted_body.0, fitted_body.1);
    let hit_rect = HitRect {
        x: hit_body.x + body_offset.0,
        y: hit_body.y + body_offset.1,
        width: hit_body.width,
        height: hit_body.height,
    };
    PetLayout {
        size,
        body_size: (size, body_h),
        window_size: (area.width, area.height),
        body_offset,
        window_pos,
        body_box: fitted_body,
        hit_rect,
    }
}

fn monitor_rects_or_fallback(infos: &[MonitorInfo], fallback_screen: (i32, i32)) -> Vec<Rect> {
    if infos.is_empty() {
        return vec![Rect {
            x: 0.0,
            y: 0.0,
            width: f64::from(fallback_screen.0.max(1)),
            height: f64::from(fallback_screen.1.max(1)),
        }];
    }
    infos.iter().map(MonitorInfo::area).collect()
}

fn walk_space_for(rects: &[Rect]) -> gd::WalkAreaSpace {
    gd::WalkAreaSpace::new(rects).unwrap_or_else(|| gd::WalkAreaSpace {
        origin: (0.0, 0.0),
        size: (1.0, 1.0),
        local_areas: vec![Rect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        }],
    })
}

/// 以绑定显示器全局区域作为窗口覆盖范围，以全局身体盒为输入的布局。
/// `body_box` 始终为全局坐标；`body_offset`/`hit_rect` 为窗口局部（相对所属显示器原点）。
fn layout_for_bound_area(
    size: f64,
    body_global: (f64, f64),
    bound_area: Rect,
    areas: &[Rect],
) -> PetLayout {
    let body_h = size * 9.0 / 16.0;
    let hit_body = geometry::scaled_hit_rect(size);
    let reach = geometry::reach_inset(&hit_body, size, body_h);
    // 夹取参考区域：身体中心所在（或最近）显示器，使跨屏时不会先被旧屏 reach 夹回。
    let clamp_area = gd::monitor_index_for_body(areas, body_global, size)
        .and_then(|index| areas.get(index).copied())
        .unwrap_or(bound_area);
    let fit = geometry::fit_window_in_area(geometry::FitWindowInput {
        body_x: body_global.0 - bound_area.x,
        body_y: body_global.1 - bound_area.y,
        width: bound_area.width,
        height: bound_area.height,
        body_width: size,
        body_height: body_h,
        inset_x: 0.0,
        inset_y: 0.0,
        reach: Some(reach),
        area: Some(Rect {
            x: clamp_area.x - bound_area.x,
            y: clamp_area.y - bound_area.y,
            width: clamp_area.width,
            height: clamp_area.height,
        }),
        pin: None,
    });
    let fitted_body = (
        fit.x + fit.offset_x + bound_area.x,
        fit.y + fit.offset_y + bound_area.y,
    );
    let body_offset = (fitted_body.0 - bound_area.x, fitted_body.1 - bound_area.y);
    let hit_rect = HitRect {
        x: hit_body.x + body_offset.0,
        y: hit_body.y + body_offset.1,
        width: hit_body.width,
        height: hit_body.height,
    };
    PetLayout {
        size,
        body_size: (size, body_h),
        window_size: (bound_area.width, bound_area.height),
        body_offset,
        window_pos: (0, 0),
        body_box: fitted_body,
        hit_rect,
    }
}

#[cfg(test)]
fn anchor_body(size: f64, position: &config::PositionSpec, screen: (i32, i32)) -> (f64, f64) {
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

fn bubble_slot_name(slot: BubbleSlot) -> &'static str {
    match slot {
        BubbleSlot::Note => "note",
        BubbleSlot::Todo => "todo",
        BubbleSlot::WorkTerminal => "work-terminal",
        BubbleSlot::Whisper => "whisper",
        BubbleSlot::Balance => "balance",
        BubbleSlot::Env => "env",
        BubbleSlot::Work => "work",
        BubbleSlot::None => "none",
    }
}

fn truncate_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().take(80).collect();
    chars.into_iter().collect()
}

/// 播完回调是否按 ignore 处理：冻结或拖拽/按压中（still enters apply_ended_cue）。
fn ignore_ended_cue(frozen: bool, drag_active: bool) -> bool {
    frozen || drag_active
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

/// 窗口映射后设置输入区（命中框 ∪ 可点击气泡）；Wayland FFI 不可行时退化为裁剪窗口。
fn set_input_region_rects(window: &gtk4::Window, rects: &[(i32, i32, i32, i32)]) -> bool {
    wayland_input::set_input_region_rects(window, rects)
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

/// 构造桌宠气泡文字标签：硬限制最多 3 行并用末尾省略号截断，防止任何来源的长文本
/// 或未断行路径把桌宠气泡撑成超高竖条。
fn configure_bubble_label(max_chars: i32, attrs: &gtk4::pango::AttrList) -> gtk4::Label {
    let bubble_label = gtk4::Label::new(None);
    bubble_label.set_wrap(true);
    bubble_label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    bubble_label.set_max_width_chars(max_chars.clamp(14, 24));
    bubble_label.set_lines(3);
    bubble_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    bubble_label.set_attributes(Some(attrs));
    bubble_label.set_halign(gtk4::Align::Center);
    bubble_label.set_can_target(false);
    bubble_label
}

#[cfg(test)]
mod tests {
    use super::{
        anchor_body, crop_frame, layer, layout_for, next_random, scaled_hit_box, BubbleSlot,
        WorkState, CANVAS_HIT_BOX, HIT_BOX_HEIGHT, HIT_BOX_WIDTH, PET_STYLE,
    };
    use crate::config::Config;
    use crate::dsh_client::{FallbackUpdate, SessionEvent, SessionMeta, WorkEvent, WorkStreamMsg};
    use crate::pet::bubble::LocalSay;
    use crate::pet::config::{Corner, Facing, PositionSpec};
    use crate::pet::menu::{MenuLeaf, MenuNode};
    use bot_glance_core::backend::BackendId;
    use gtk4::prelude::*;
    use gtk4_layer_shell::{Edge, Layer, LayerShell};
    use serde_json::json;
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    #[test]
    fn layout_for_bound_area_handles_negative_origin_rebind_and_single_monitor_parity() {
        use super::{layout_for_bound_area, layout_for_with_font};
        use crate::pet::geometry::Rect;

        let left = Rect {
            x: -1280.0,
            y: 0.0,
            width: 1280.0,
            height: 720.0,
        };
        let right = Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        };
        let areas = vec![left, right];

        // 负原点屏上的全局身体盒：局部偏移 = global - area.origin，且 body_box 保持全局坐标。
        let body = (-1100.0, 250.0);
        let l = layout_for_bound_area(240.0, body, left, &areas);
        assert_eq!(l.body_box, body);
        assert_eq!(l.body_offset, (180.0, 250.0));
        assert_eq!(l.window_size, (1280.0, 720.0));
        assert_eq!(l.window_pos, (0, 0));
        assert_eq!(l.hit_rect.x, l.body_offset.0 + 75.0);

        // 跨到右侧屏后只改显示器原点，全局身体盒不变、窗口局部偏移随之换算。
        let moved = (40.0, 260.0);
        let l_left_still = layout_for_bound_area(240.0, moved, left, &areas);
        assert_eq!(l_left_still.body_box, moved);
        assert_eq!(left.x + l_left_still.body_offset.0, moved.0);
        let l_right = layout_for_bound_area(240.0, moved, right, &areas);
        assert_eq!(right.x + l_right.body_offset.0, moved.0);
        assert_eq!(l_right.body_box, moved);

        // 指针局部坐标换算全局：(origin + local) 跨绑定换算不跳变。
        let local_on_left = (moved.0 - left.x - 50.0, moved.1 - left.y);
        let local_on_right = (moved.0 - right.x - 50.0, moved.1 - right.y);
        assert_eq!(
            (left.x + local_on_left.0, left.y + local_on_left.1),
            (right.x + local_on_right.0, right.y + local_on_right.1),
        );

        // 单屏（原点 0,0）时与历史 layout_for_with_font 完全一致。
        let screen = (1755, 1097);
        let legacy_area = Rect {
            x: 0.0,
            y: 0.0,
            width: 1755.0,
            height: 1097.0,
        };
        for body in [(1000.0, 800.0), (-100.0, 100.0), (1269.0, 100.0)] {
            let new = layout_for_bound_area(462.0, body, legacy_area, &[legacy_area]);
            let old = layout_for_with_font(462.0, body, None, screen);
            assert_eq!(new.body_box, old.body_box);
            assert_eq!(new.body_offset, old.body_offset);
            assert_eq!(new.hit_rect, old.hit_rect);
            assert_eq!(new.window_size, old.window_size);
            assert_eq!(new.window_pos, old.window_pos);
        }
    }

    #[test]
    fn work_bubble_target_keeps_its_backend() {
        let target = super::work_bubble_target(BackendId::Alma, "thread-1".to_owned());
        assert_eq!(target.backend, BackendId::Alma);
        assert_eq!(target.conversation_id.as_deref(), Some("thread-1"));
    }

    #[test]
    fn workspace_stream_filter_only_ignores_dsh_mirrors() {
        assert!(super::is_workspace_stream_delta(
            BackendId::Dsh,
            "session-1",
            Some("session-1")
        ));
        assert!(!super::is_workspace_stream_delta(
            BackendId::Dsh,
            "run-1",
            Some("session-1")
        ));
        assert!(!super::is_workspace_stream_delta(
            BackendId::Alma,
            "run-1",
            Some("run-1")
        ));
    }

    #[test]
    fn hit_box_scales_to_the_462_window() {
        assert_eq!(scaled_hit_box(), (144, 36, 174, 206));
    }

    #[test]
    fn bubble_label_caps_long_raw_path_to_three_lines() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let mut font_desc = gtk4::pango::FontDescription::new();
            font_desc.set_absolute_size(13.0 * f64::from(gtk4::pango::SCALE));
            let attrs = gtk4::pango::AttrList::new();
            attrs.insert(gtk4::pango::AttrFontDesc::new(&font_desc));
            let label = super::configure_bubble_label(18, &attrs);
            assert_eq!(label.lines(), 3);
            assert_eq!(label.ellipsize(), gtk4::pango::EllipsizeMode::End);
            label.set_text(
                "glance/src/settings/assistant_page.rs/home/brokenshine/Projects/monorepo/apps/agents/bot-glance/crates/bot-glance/src/settings/general_page.rs/home/brokenshine/Projects/monorepo/apps/agents/bot-glance/crates/bot-glance/src/settings/model.rs/extra/extra/extra/extra/extra/extra/extra",
            );
            let (_, nat_h, _, _) = label.measure(gtk4::Orientation::Vertical, 180);
            assert!(
                nat_h <= 96,
                "3-line capped bubble should stay compact instead of growing tall, got {nat_h}px"
            );
        });
    }

    #[test]
    fn bubble_strip_clears_pet_head_and_toast_anchor_avoids_bubble() {
        let layout = layout_for(462.0, (1200.0, 700.0), (1920, 1080));
        let bottom = super::bubble_strip_bottom(&layout);
        // 气泡底边必须高于角色命中框顶边（头饰/呆毛之上），留出净空不遮挡贴图。
        assert!(
            f64::from(bottom) < layout.hit_rect.y - 10.0,
            "bubble bottom {bottom} should sit cleanly above hit_rect top {}",
            layout.hit_rect.y
        );
        // 提醒条锚点：气泡未显时预留上移净空、气泡已显时包住更高顶边，且保留底边不变。
        let body = (1200, 700, 462, 260);
        let without_bubble = super::toast_anchor_for(body, None);
        assert_eq!(without_bubble.0, body.0);
        assert!(without_bubble.1 < body.1);
        assert_eq!(without_bubble.1 + without_bubble.3, body.1 + body.3);
        let with_tall_bubble = super::toast_anchor_for(body, Some((1300, 610, 200, 110)));
        assert_eq!(with_tall_bubble.1, 610);
        assert_eq!(with_tall_bubble.1 + with_tall_bubble.3, body.1 + body.3);
    }

    #[test]
    fn bubble_tail_tapers_from_the_bubble_edge_to_a_centered_tip() {
        use gtk4::cairo::{Context, Format, ImageSurface};

        let (width, height) = (super::BUBBLE_TAIL_WIDTH, super::BUBBLE_TAIL_HEIGHT);
        let mut surface =
            ImageSurface::create(Format::ARgb32, width, height).expect("tail image surface");
        let cr = Context::new(&surface).expect("tail cairo context");
        // 用纯红画一遍：顺带验证填充色确实来自传入的颜色（界面里是 `.dsh-pet-tail` 的 `color`）。
        super::paint_bubble_tail(&cr, gtk4::gdk::RGBA::new(1.0, 0.0, 0.0, 1.0), width, height);
        drop(cr);
        surface.flush();
        let stride = surface.stride() as usize;
        let data = surface.data().expect("tail pixels");
        let pixel = |x: i32, y: i32| -> u32 {
            let offset = y as usize * stride + x as usize * 4;
            u32::from_ne_bytes([
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ])
        };
        // 抗锯齿下的“覆盖宽度”与水平质心：不去猜阈值，直接把 alpha 当覆盖度累加。
        let row_coverage = |y: i32| -> (f64, f64) {
            let mut cover = 0.0;
            let mut moment = 0.0;
            for x in 0..width {
                let alpha = f64::from((pixel(x, y) >> 24) & 0xFF) / 255.0;
                cover += alpha;
                moment += alpha * (f64::from(x) + 0.5);
            }
            (cover, moment / cover.max(f64::EPSILON))
        };

        // 顶边整条贴住气泡底边：不留缝，也不比 24px 更宽。
        let (top_cover, top_center) = row_coverage(0);
        assert!(
            (top_cover - f64::from(width)).abs() < 1.0,
            "top edge should cover the full {width}px bubble edge, got {top_cover}"
        );
        let center_line = f64::from(width) / 2.0;
        assert!(
            (top_center - center_line).abs() < 0.5,
            "top edge should be centered on the bubble, got {top_center}"
        );

        // 每往下一行都收窄、始终压在中线上：尖角不会越出气泡底边，也不会歪。
        let mut previous = top_cover;
        for y in 1..height {
            let (cover, center) = row_coverage(y);
            assert!(
                cover > 0.0,
                "tail row {y} should still be filled all the way to the tip"
            );
            assert!(
                cover <= previous + 0.05,
                "tail row {y} grew wider than the row above ({previous} -> {cover})"
            );
            assert!(
                (center - center_line).abs() < 1.0,
                "tail row {y} drifted off the bubble centre ({center})"
            );
            previous = cover;
        }
        // 尖端收成一个点，且左右下角留空（没有把 24x9 整块涂满）。
        let (tip_cover, _) = row_coverage(height - 1);
        assert!(
            tip_cover < 4.0,
            "the bottom row should taper to a point, got {tip_cover}px of coverage"
        );
        assert_eq!(
            pixel(0, height - 1),
            0,
            "the bottom-left corner stays clear"
        );
        assert_eq!(
            pixel(width - 1, height - 1),
            0,
            "the bottom-right corner stays clear"
        );

        // 填充色就是传进来的颜色（ARGB32 里高 8 位是 alpha、接着是 R/G/B）。
        let sample = pixel(width / 2, 0);
        assert_eq!((sample >> 24) & 0xFF, 0xFF, "tail should be opaque");
        assert_eq!(
            (sample >> 16) & 0xFF,
            0xFF,
            "red channel comes from the token"
        );
        assert_eq!(sample & 0x0000_FFFF, 0, "green/blue channels stay at zero");
    }

    #[test]
    fn bubble_tail_widget_is_passive_and_sized_for_the_bubble_edge() {
        let _ = crate::test_ui::on_gtk_thread(|| {
            let tail = super::create_bubble_tail();
            assert!(tail.has_css_class("dsh-pet-tail"));
            assert!(!tail.can_target(), "the tail must never eat pointer events");
            assert!(!tail.is_visible(), "the tail starts hidden with its bubble");
            assert_eq!(
                (
                    tail.property::<i32>("width-request"),
                    tail.property::<i32>("height-request")
                ),
                (super::BUBBLE_TAIL_WIDTH, super::BUBBLE_TAIL_HEIGHT),
                "the tail reserves exactly its 24x9 drawing box"
            );
        });
    }

    #[test]
    fn ended_cue_is_ignored_while_frozen_or_pressing_dragging() {
        assert!(super::ignore_ended_cue(true, false));
        assert!(super::ignore_ended_cue(false, true));
        assert!(super::ignore_ended_cue(true, true));
        assert!(!super::ignore_ended_cue(false, false));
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
    fn layout_fills_the_output_and_clamps_body_with_reach() {
        let screen = (1755, 1097);
        let position = PositionSpec {
            corner: Corner::TopRight,
            margin_x: 24.0,
            margin_y: 100.0,
        };
        let body = anchor_body(462.0, &position, screen);
        assert_eq!(body, (1755.0 - 462.0 - 24.0, 100.0));
        let layout = layout_for(462.0, body, screen);
        assert_eq!(layout.window_size, (1755.0, 1097.0));
        assert_eq!(layout.window_pos, (0, 0));
        assert_eq!(layout.body_offset, body);
        assert_eq!(layout.body_box, body);
        assert_eq!(
            super::geometry::hit_rect_i32(&layout.hit_rect),
            (1413, 136, 174, 206)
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
        assert_eq!(layout.window_size, (1755.0, 1097.0));
        assert_eq!(layout.window_pos, (0, 0));
        assert_eq!(layout.body_offset, bottom);
        assert_eq!(layout.body_box, bottom);

        // 越界摆放：reach 允许命中区挂出屏幕，窗口仍固定在原点，偏移即钳制后的全局位置。
        let layout = layout_for(462.0, (-100.0, 100.0), screen);
        assert_eq!(layout.window_pos, (0, 0));
        assert!(layout.body_offset.0 < 0.0);
        assert_eq!(
            layout.window_pos.0 as f64 + layout.body_offset.0,
            layout.body_box.0
        );

        // 表达式覆盖负零等边界：屏幕比角色还小时仍产出有限值。
        let tiny_screen = layout_for(2000.0, (0.0, 0.0), (600, 400));
        assert_eq!(tiny_screen.window_pos, (0, 0));
        assert_eq!(tiny_screen.window_size, (600.0, 400.0));
        assert!(tiny_screen.body_box.0.is_finite());
    }

    #[test]
    fn layout_ignores_bubble_font_and_uses_screen_rect() {
        let screen = (2000, 1500);
        let font = crate::pet::config::FontConfig {
            family: "candy".to_owned(),
            size: 42.0,
            follow_pet: true,
        };
        let layout = super::layout_for_with_font(462.0, (1000.0, 800.0), Some(&font), screen);
        assert_eq!(layout.window_size, (2000.0, 1500.0));
        assert_eq!(layout.window_pos, (0, 0));
        assert_eq!(layout.body_box, (1000.0, 800.0));
        assert_eq!(layout.body_offset, (1000.0, 800.0));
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

        let mut beta = main.clone();
        beta.id = "beta".to_owned();
        let all = vec![main.clone(), beta.clone()];
        assert_eq!(super::select_pets(all.clone(), "").len(), 2);
        let selected = super::select_pets(all.clone(), "beta");
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].id, "beta");
        assert_eq!(
            super::select_pets(all, "missing").len(),
            2,
            "找不到已选 id 时退回全部桌宠"
        );

        let specs = super::resolve_instance_specs(vec![main, web_pet, ghost_pet], &roots);
        assert_eq!(specs.len(), 1, "仅 ghost 缺 idle 应被跳过，main 仍保留");
        assert_eq!(specs[0].config.id, "main");
        assert_eq!(specs[0].available[0].0, "待机呼吸休闲");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 真机验收（手动）：用真实 dsh-pet 素材启动桌宠，验证层、透明、动画帧变化与销毁。
    /// `BOT_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets cargo test live_pet_playback -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_pet_playback() {
        crate::logging::init();
        let assets_dir = match std::env::var("BOT_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set BOT_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) = crate::test_ui::registered_application("org.botglance.App.M9Test.Live")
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
            "org.botglance.App.M9Test.Live",
            "the pet never takes focus"
        );
        let snapshot = pet.snapshot(std::time::Instant::now(), "main").unwrap();
        assert_eq!(
            layout.window_size,
            (f64::from(screen.0), f64::from(screen.1))
        );
        assert_eq!(layout.window_pos, (0, 0));
        assert!(
            snapshot.input_region_applied,
            "the Wayland input region is limited to the hit box"
        );
        assert_eq!(snapshot.window_pos, position);
        assert_eq!(snapshot.window_size, size);
        assert!((snapshot.body_box.0 - layout.body_box.0).abs() < 1e-6);
        assert!((snapshot.body_box.1 - layout.body_box.1).abs() < 1e-6);
        assert_eq!(
            snapshot.input_region_rects,
            vec![super::geometry::hit_rect_i32(&layout.hit_rect)],
            "no bubble -> input region is the hit box only"
        );
        assert_eq!(snapshot.bubble_slot, BubbleSlot::None);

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

        // 窗口四角、边中点与气泡预留边距区（都在角色命中框外）必须和窗口出现前逐像素一致。
        let scale = width as f64 / f64::from(size.0);
        let sample = |logical_x: f64, logical_y: f64| -> (usize, usize) {
            (
                ((logical_x * scale) as usize).min(width - 1),
                ((logical_y * scale) as usize).min(height - 1),
            )
        };
        let max_x = f64::from(size.0) - 3.0;
        let max_y = f64::from(size.1) - 3.0;
        let mid_x = f64::from(size.0) / 2.0;
        let mid_y = f64::from(size.1) / 2.0;
        for (logical_x, logical_y) in [
            (2.0, 2.0),
            (max_x, 2.0),
            (2.0, max_y),
            (max_x, max_y),
            (2.0, mid_y),
            (max_x, mid_y),
            (mid_x, 2.0),
            (mid_x, max_y),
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

    /// 真机验收（手动）：多实例、display 过滤、JSONC 用户覆盖、pet pack 缺专属动画根被跳过、
    /// 随机链推进、全部不可用回退与资源基线。
    /// `BOT_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets cargo test live_pet_multi -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_pet_multi() {
        crate::logging::init();
        let assets_dir = match std::env::var("BOT_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set BOT_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) =
                crate::test_ui::registered_application("org.botglance.App.M9Test.LiveMulti")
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
            "only alpha/beta create windows; web-only/invalid/pack-without-animation-dir are skipped"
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
            crate::pet::config::read_all_config(&roots, true).expect("read user config for mixed");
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
        let actions = crate::widget::Actions {
            open_main: std::rc::Rc::new(|| {}),
            reconnect: std::rc::Rc::new(|| {}),
            submit_prompt: std::rc::Rc::new(|_, _| Ok(())),
            new_chat: std::rc::Rc::new(|| {}),
            ds_bot_bound: std::rc::Rc::new(|| false),
            ..crate::widget::Actions::stub()
        };
        let widget = crate::widget::Widget::new(app, &config.widget, screen, actions);
        wait_until("fallback widget maps", || {
            count_layers("bot-glance-widget") >= 1
        });
        drop(widget);
        wait_until("fallback widget disappears", || {
            count_layers("bot-glance-widget") == 0
        });
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 真机验收（手动）：pet pack 平铺动画根、跨条目素材隔离、重复 id 与缺素材跳过。
    /// `BOT_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets just test-live live_pet_pack`
    #[test]
    #[ignore]
    fn live_pet_pack() {
        crate::logging::init();
        let assets_dir = match std::env::var("BOT_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set BOT_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) =
                crate::test_ui::registered_application("org.botglance.App.M9Test.LivePack")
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
                live_pet_pack_body(&app, screen, &assets_dir);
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

    fn live_pet_pack_body(app: &gtk4::Application, screen: (i32, i32), assets_dir: &str) {
        let assets_root = std::path::Path::new(assets_dir);
        let idle_name = super::assets::parse_idle(
            &std::fs::read_to_string(assets_root.join("config.jsonc"))
                .expect("read test package config"),
        )
        .expect("parse test package idle")[0]
            .clone();
        let source_video = assets_root.join("webm").join(format!("{idle_name}.webm"));
        assert!(
            source_video.is_file(),
            "missing test animation {}",
            source_video.display()
        );

        let base = empty_temp_dir("live-pet-pack");
        let user_root = base.join("user");
        std::fs::create_dir_all(&user_root).expect("create user root");
        let _env = EnvGuard::set("DSH_PET_DATA_DIR", &user_root);
        std::fs::write(
            user_root.join("main-config.jsonc"),
            r#"{
                "pets": [{
                    "id": "main", "name": "主", "size": 300, "display": "desktop",
                    "position": {"corner": "top-left", "marginX": 30, "marginY": 40}
                }]
            }"#,
        )
        .expect("write main config");
        let pet_dir = user_root.join("pet");
        let pack_dir = pet_dir.join("packy-animation");
        std::fs::create_dir_all(&pack_dir).expect("create pack animation dir");
        std::os::unix::fs::symlink(&source_video, pack_dir.join(format!("{idle_name}.webm")))
            .expect("link pack animation");
        std::fs::write(
            pet_dir.join("packy-config.jsonc"),
            r#"{
                "pets": [
                    {"id": "main", "name": "克隆"},
                    {"id": "packy", "name": "包宠", "size": 240, "display": "desktop",
                     "position": {"corner": "bottom-right", "marginX": 40, "marginY": 60}}
                ]
            }"#,
        )
        .expect("write packy config");
        // 没有专属动画根的 pack：严格隔离，缺素材跳过且不回落主素材链。
        std::fs::write(
            pet_dir.join("missing-config.jsonc"),
            r#"{"pets": [{"id": "missing", "name": "缺", "size": 220, "display": "desktop"}]}"#,
        )
        .expect("write missing pack config");
        // 重复 id 的后出现 pack：整条跳过；全重复的 pack 不克隆 id="main"。
        std::fs::write(
            pet_dir.join("zdupe-config.jsonc"),
            r#"{"pets": [{"id": "packy", "name": "重复"}]}"#,
        )
        .expect("write duplicate pack config");
        std::fs::write(
            pet_dir.join("zempty-config.jsonc"),
            r#"{"pets": [{"id": "main", "name": "克隆"}]}"#,
        )
        .expect("write all-duplicate pack config");

        let mut config = crate::config::Config::default();
        config.pet.enabled = true;
        config.pet.assets_dir = assets_dir.to_owned();
        config.pet.layer = "overlay".to_owned();
        let main_position = PositionSpec {
            corner: Corner::TopLeft,
            margin_x: 30.0,
            margin_y: 40.0,
        };
        let pack_position = PositionSpec {
            corner: Corner::BottomRight,
            margin_x: 40.0,
            margin_y: 60.0,
        };
        let main_layout = layout_for(300.0, anchor_body(300.0, &main_position, screen), screen);
        let pack_layout = layout_for(240.0, anchor_body(240.0, &pack_position, screen), screen);
        let main_size = (
            main_layout.window_size.0.round() as i32,
            main_layout.window_size.1.round() as i32,
        );
        let pack_size = (
            pack_layout.window_size.0.round() as i32,
            pack_layout.window_size.1.round() as i32,
        );
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&shots).expect("create screenshot directory");
        let bare = shots.join("pet-pack-bare.png");
        grab(pack_layout.window_pos, pack_size, &bare);

        let world = super::PetWorld::try_start(app, &config, screen)
            .expect("pack world starts with main and packy");
        wait_until("main and pack layers map", || {
            count_layers(super::NAMESPACE) >= 2
        });
        pump(Duration::from_millis(600));
        assert_eq!(
            count_layers(super::NAMESPACE),
            2,
            "only main and packy create windows; missing/duplicate packs are skipped"
        );
        let snapshots = world.snapshots(Instant::now());
        assert_eq!(snapshots.len(), 2);
        let ids: Vec<&str> = snapshots
            .iter()
            .map(|snapshot| snapshot.id.as_str())
            .collect();
        assert_eq!(ids, ["main", "packy"]);
        let pack = snapshots
            .iter()
            .find(|snapshot| snapshot.id == "packy")
            .unwrap();
        assert_eq!(pack.asset_root, "packy");
        assert!(pack.input_region_applied);
        assert_eq!(pack.window_size, pack_size);
        assert_eq!(pack.window_pos, pack_layout.window_pos);
        let main_snapshot = snapshots
            .iter()
            .find(|snapshot| snapshot.id == "main")
            .unwrap();
        assert_eq!(main_snapshot.asset_root, "main");
        assert_eq!(main_snapshot.window_size, main_size);
        let description = world.describe();
        for needle in [
            "id=packy",
            "assetRoot=packy extra=true",
            "assetRoot=main extra=false",
            "user_root=",
            user_root.to_str().unwrap(),
        ] {
            assert!(
                description.contains(needle),
                "describe missing {needle:?}: {description}"
            );
        }
        for unwanted in ["id=missing", "id=zdupe", "id=zempty"] {
            assert!(
                !description.contains(unwanted),
                "describe leaks {unwanted}: {description}"
            );
        }

        // 专属平铺动画根确实画出角色，窗口角落保持透明。
        pump(Duration::from_secs(1));
        let shot = shots.join("pet-pack.png");
        grab(pack_layout.window_pos, pack_size, &shot);
        let (bare_pixels, width, height) = read_pixels(&bare);
        let (pixels, shot_width, shot_height) = read_pixels(&shot);
        assert_eq!((shot_width, shot_height), (width, height));
        let visible = changed_pixels(&bare_pixels, &pixels);
        assert!(
            visible > 150,
            "pack character is visible: only {visible} pixels differ from the bare desktop"
        );
        let scale = width as f64 / f64::from(pack_size.0);
        let x = ((2.0 * scale) as usize).min(width - 1);
        let y = ((2.0 * scale) as usize).min(height - 1);
        assert_eq!(
            pixel_at(&pixels, width, x, y),
            pixel_at(&bare_pixels, width, x, y),
            "pack window corner stays transparent"
        );

        drop(world);
        wait_until("pack layers disappear", || {
            count_layers(super::NAMESPACE) == 0
        });
        drop(_env);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 真机验收（手动）：点击回应（clicks + 挤压）、睡觉三段与点击唤醒、点击空池。
    /// `BOT_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets cargo test live_pet_click_sleep -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_pet_click_sleep() {
        crate::logging::init();
        let assets_dir = match std::env::var("BOT_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set BOT_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) =
                crate::test_ui::registered_application("org.botglance.App.M9Test.LiveClickSleep")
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
        assert_eq!(
            sleeping.bubble_slot,
            super::bubble::BubbleSlot::Whisper,
            "sleep start text populates the whisper bubble"
        );
        assert_eq!(sleeping.bubble_text, sleeping.whisper);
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
        assert_eq!(waking.bubble_slot, super::bubble::BubbleSlot::Whisper);
        assert_eq!(waking.bubble_text, waking.whisper);
        wait_until_for(
            "sleep end hands back to the random chain",
            Duration::from_secs(20),
            &mut || {
                world
                    .snapshot(std::time::Instant::now(), "main")
                    .is_some_and(|snapshot| {
                        snapshot.sleep_phase.is_none() && snapshot.anim != "睡觉-起来"
                    })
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

    fn find_menu_leaf(nodes: &[MenuNode], label: &str) -> Option<MenuLeaf> {
        for node in nodes {
            match node {
                MenuNode::Leaf(leaf) => {
                    if leaf.label == label {
                        return Some(leaf.clone());
                    }
                }
                MenuNode::Branch { children, .. } => {
                    if let Some(found) = find_menu_leaf(children, label) {
                        return Some(found);
                    }
                }
            }
        }
        None
    }

    fn body_center(body: (f64, f64), size: f64) -> (f64, f64) {
        (body.0 + size / 2.0, body.1 + size * 9.0 / 32.0)
    }

    fn write_live_user_config(root: &std::path::Path, pets_json: &str) {
        std::fs::write(
            root.join("main-config.jsonc"),
            format!(
                r#"{{
                    "pets": {pets_json}
                }}"#
            ),
        )
        .expect("write live user config");
    }

    /// 真机验收（手动）：拖拽阈值/拖拽动画/弹簧跟随、落点写回 `[pet.positions]` 并保留其它表、
    /// 抛掷落定、弹弓与两宠互撞。
    /// `BOT_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets just test-live live_pet_drag`
    #[test]
    #[ignore]
    fn live_pet_drag() {
        crate::logging::init();
        let assets_dir = match std::env::var("BOT_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set BOT_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) =
                crate::test_ui::registered_application("org.botglance.App.M9Test.LiveDrag")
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
                live_pet_drag_body(&app, screen, &assets_dir);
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

    fn live_pet_drag_body(app: &gtk4::Application, screen: (i32, i32), assets_dir: &str) {
        let base = empty_temp_dir("live-pet-drag");
        let user_root = base.join("user");
        std::fs::create_dir_all(&user_root).expect("create user root");
        write_live_user_config(
            &user_root,
            r#"[{
                "id": "main", "name": "默认", "size": 300, "display": "both",
                "position": {"corner": "top-left", "marginX": 200, "marginY": 180}
            }]"#,
        );
        let xdg = base.join("xdg");
        let config_dir = xdg.join("bot-glance");
        std::fs::create_dir_all(&config_dir).expect("create config dir");
        let config_path = config_dir.join("config.toml");
        std::fs::write(
            &config_path,
            format!(
                "# 手写表\n[dsh]\ncustom = \"keep\"\n\n[pet]\nenabled = true\nlayer = \"overlay\"\nassets_dir = \"{assets_dir}\"\n\n[pet.positions.other]\nx = 1\ny = 2\n\n[extra]\nfoo = 7\n"
            ),
        )
        .expect("write isolated config");
        let _env_user = EnvGuard::set("DSH_PET_DATA_DIR", &user_root);
        let _env_xdg = EnvGuard::set("XDG_CONFIG_HOME", &xdg);
        let mut config = Config::default();
        config.pet.enabled = true;
        config.pet.assets_dir = assets_dir.to_owned();
        config.pet.layer = "overlay".to_owned();
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&shots).expect("create screenshot directory");

        let world = super::PetWorld::try_start(app, &config, screen)
            .expect("PetWorld starts for drag test");
        wait_until("drag pet layer maps", || {
            count_layers(super::NAMESPACE) >= 1
        });
        pump(Duration::from_millis(500));
        let initial = world
            .snapshot(Instant::now(), "main")
            .expect("main snapshot");
        assert_eq!(initial.anim, "待机呼吸休闲");
        assert!(!initial.flying);
        let size = 300.0;
        let hit_center = body_center(initial.body_box, size);
        let before_shot = shots.join("pet-drag-before.png");
        grab(initial.window_pos, initial.window_size, &before_shot);

        // ① 位移 <5px 视为点击：点击回应、seq 递增、不进入拖拽也不飞行。
        let t = Instant::now();
        world.pointer_down_at("main", hit_center, t);
        world.pointer_move_at(
            "main",
            (hit_center.0 + 2.0, hit_center.1 + 1.0),
            t + Duration::from_millis(10),
        );
        assert!(!world.snapshot(Instant::now(), "main").unwrap().dragging);
        world.pointer_up_at(
            "main",
            (hit_center.0 + 2.0, hit_center.1 + 1.0),
            t + Duration::from_millis(20),
        );
        world.click_at("main", t + Duration::from_millis(30));
        let clicked = world.snapshot(Instant::now(), "main").unwrap();
        assert!(
            clicked.anim.starts_with("点击回应-"),
            "click anim was {}",
            clicked.anim
        );
        assert!(clicked.once);
        assert_eq!(clicked.seq, initial.seq + 1);
        assert!(!clicked.dragging && !clicked.flying);
        pump(Duration::from_millis(300));
        let clicked_after = world.snapshot(Instant::now(), "main").unwrap();
        assert!(
            clicked_after.squash_count > initial.squash_count,
            "click should start a squash"
        );

        // ② 位移 ≥5px 进入拖拽：拖拽动画一次、弹簧跟随、松手原地落下并写回配置。
        let before_drag = world.snapshot(Instant::now(), "main").unwrap();
        let t = Instant::now();
        world.pointer_down_at("main", hit_center, t);
        world.pointer_move_at(
            "main",
            (hit_center.0 + 10.0, hit_center.1),
            t + Duration::from_millis(10),
        );
        let dragging = world.snapshot(Instant::now(), "main").unwrap();
        assert!(dragging.dragging);
        assert_eq!(dragging.anim, "被鼠标拖拽悬空反馈");
        pump(Duration::from_millis(220));
        let followed = world.snapshot(Instant::now(), "main").unwrap();
        assert!(
            followed.body_box.0 > before_drag.body_box.0 + 0.5,
            "spring follow should move the pet toward the pointer: before={:?} after={:?}",
            before_drag.body_box,
            followed.body_box
        );
        pump(Duration::from_millis(320));
        let release_pos = (hit_center.0 + 10.0, hit_center.1);
        world.pointer_up_at("main", release_pos, Instant::now());
        let placed = world.snapshot(Instant::now(), "main").unwrap();
        assert!(!placed.dragging && !placed.flying);
        assert_ne!(placed.anim, "被鼠标拖拽悬空反馈");
        let document: toml::Value =
            toml::from_str(&std::fs::read_to_string(&config_path).expect("read config"))
                .expect("parse saved config");
        assert_eq!(document["dsh"]["custom"].as_str(), Some("keep"));
        assert_eq!(document["extra"]["foo"].as_integer(), Some(7));
        assert_eq!(
            document["pet"]["positions"]["other"]["x"].as_integer(),
            Some(1)
        );
        let saved_x = document["pet"]["positions"]["main"]["x"]
            .as_integer()
            .expect("saved pet x") as i32;
        let saved_y = document["pet"]["positions"]["main"]["y"]
            .as_integer()
            .expect("saved pet y") as i32;
        assert!((f64::from(saved_x) - placed.body_box.0).abs() <= 1.0);
        assert!((f64::from(saved_y) - placed.body_box.1).abs() <= 1.0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&config_path)
                .expect("stat config")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let placed_shot = shots.join("pet-drag-placed.png");
        grab(placed.window_pos, placed.window_size, &placed_shot);

        // ②b 拖向屏幕外松手：落点按 24px 可见下限 clampReachableBox 并写回。
        let clamp_center = body_center(placed.body_box, size);
        let t = Instant::now();
        world.pointer_down_at("main", clamp_center, t);
        world.pointer_move_at("main", (-2000.0, -2000.0), t + Duration::from_millis(10));
        pump(Duration::from_millis(240));
        pump(Duration::from_millis(320));
        world.pointer_up_at("main", (-2000.0, -2000.0), Instant::now());
        let clamped_placed = world.snapshot(Instant::now(), "main").unwrap();
        let viewport = (f64::from(screen.0), f64::from(screen.1));
        let expected_clamp =
            super::geometry::clamp_reachable_box((-2000.0, -2000.0), viewport, size, 0.0);
        assert!((clamped_placed.body_box.0 - expected_clamp.0).abs() < 2.0);
        assert!((clamped_placed.body_box.1 - expected_clamp.1).abs() < 2.0);
        assert!(
            clamped_placed.body_box.0 < placed.body_box.0 - 100.0,
            "dragging off-screen should move the pet to the reachable left clamp: {:?} -> {:?}",
            placed.body_box,
            clamped_placed.body_box
        );

        // ②c 持久化位置在重载后恢复（reload 从 config.toml 读回 [pet.positions.main]）。
        world.reload_from_disk();
        wait_until("reloaded drag pet layer maps", || {
            count_layers(super::NAMESPACE) >= 1
        });
        pump(Duration::from_millis(500));
        let reloaded = world.snapshot(Instant::now(), "main").unwrap();
        assert!(!reloaded.flying);
        assert!(
            (reloaded.body_box.0 - clamped_placed.body_box.0).abs() <= 1.5
                && (reloaded.body_box.1 - clamped_placed.body_box.1).abs() <= 1.5,
            "reload should restore saved position: saved={:?} reloaded={:?}",
            clamped_placed.body_box,
            reloaded.body_box
        );

        // ③ 快速甩抛：起飞、落定后在可达范围内并再次写回配置。
        let center = body_center(reloaded.body_box, size);
        let t = Instant::now();
        world.pointer_down_at("main", center, t);
        world.pointer_move_at(
            "main",
            (center.0 + 100.0, center.1),
            t + Duration::from_millis(20),
        );
        world.pointer_move_at(
            "main",
            (center.0 + 200.0, center.1),
            t + Duration::from_millis(40),
        );
        world.pointer_move_at(
            "main",
            (center.0 + 300.0, center.1),
            t + Duration::from_millis(60),
        );
        world.pointer_up_at(
            "main",
            (center.0 + 300.0, center.1),
            t + Duration::from_millis(60),
        );
        let flying = world.snapshot(Instant::now(), "main").unwrap();
        assert!(flying.flying, "fast flick should start a throw");
        assert!(
            flying.velocity.0 > 0.0,
            "throw should fly right: {:?}",
            flying.velocity
        );
        wait_until_for(
            "flight tilt follows velocity",
            Duration::from_secs(2),
            &mut || {
                world
                    .snapshot(Instant::now(), "main")
                    .is_some_and(|snapshot| snapshot.tilt_deg != 0.0)
            },
        );
        let flying_shot = shots.join("pet-drag-flying.png");
        grab(flying.window_pos, flying.window_size, &flying_shot);
        wait_until_for("thrown pet settles", Duration::from_secs(25), &mut || {
            world
                .snapshot(Instant::now(), "main")
                .is_some_and(|snapshot| !snapshot.flying)
        });
        let landed = world.snapshot(Instant::now(), "main").unwrap();
        let clamped = super::geometry::clamp_reachable_box(landed.body_box, viewport, size, 0.0);
        assert!(
            (clamped.0 - landed.body_box.0).abs() < 1.0
                && (clamped.1 - landed.body_box.1).abs() < 1.0,
            "landed box {:?} should within reachable clamp {:?}",
            landed.body_box,
            clamped
        );
        let document: toml::Value =
            toml::from_str(&std::fs::read_to_string(&config_path).expect("read config"))
                .expect("parse saved config");
        let sx = document["pet"]["positions"]["main"]["x"]
            .as_integer()
            .unwrap() as f64;
        let sy = document["pet"]["positions"]["main"]["y"]
            .as_integer()
            .unwrap() as f64;
        assert!((sx - landed.body_box.0).abs() <= 1.0);
        assert!((sy - landed.body_box.1).abs() <= 1.0);

        // ④ 弹弓：两次按下间隔 <200ms，拉向左上应向右下弹出。
        let sling_center = body_center(landed.body_box, size);
        let t1 = Instant::now();
        world.pointer_down_at("main", sling_center, t1);
        world.pointer_up_at("main", sling_center, t1 + Duration::from_millis(5));
        let t2 = Instant::now();
        assert!(
            t2.saturating_duration_since(t1) < Duration::from_millis(200),
            "second press must fall inside the slingshot window"
        );
        world.pointer_down_at("main", sling_center, t2);
        let pull_pos = (sling_center.0 - 100.0, sling_center.1 - 60.0);
        world.pointer_move_at("main", pull_pos, t2 + Duration::from_millis(10));
        pump(Duration::from_millis(260));
        world.pointer_up_at("main", pull_pos, Instant::now());
        let slung = world.snapshot(Instant::now(), "main").unwrap();
        assert!(slung.flying, "slingshot should start a flight");
        assert!(
            slung.velocity.0 > 0.0 && slung.velocity.1 > 0.0,
            "pulling upper-left should sling lower-right: {:?}",
            slung.velocity
        );
        drop(world);
        wait_until("drag pet layers disappear", || {
            count_layers(super::NAMESPACE) == 0
        });
        drop(_env_user);
        drop(_env_xdg);

        // ⑤ 两宠相撞：飞行的 alpha 撞上静态 beta，beta 被赋予速度并起飞。
        let base2 = empty_temp_dir("live-pet-collide");
        let user_root2 = base2.join("user");
        std::fs::create_dir_all(&user_root2).expect("create collide user root");
        write_live_user_config(
            &user_root2,
            r#"[
                {"id": "alpha", "name": "甲", "size": 240, "display": "both",
                 "position": {"corner": "top-left", "marginX": 200, "marginY": 200}},
                {"id": "beta", "name": "乙", "size": 240, "display": "both",
                 "position": {"corner": "top-left", "marginX": 340, "marginY": 200}}
            ]"#,
        );
        let xdg2 = base2.join("xdg");
        std::fs::create_dir_all(&xdg2).expect("create xdg2");
        let _env_user2 = EnvGuard::set("DSH_PET_DATA_DIR", &user_root2);
        let _env_xdg2 = EnvGuard::set("XDG_CONFIG_HOME", &xdg2);
        let world2 = super::PetWorld::try_start(app, &config, screen)
            .expect("PetWorld starts for collision test");
        wait_until("two collide pet layers map", || {
            count_layers(super::NAMESPACE) >= 2
        });
        pump(Duration::from_millis(500));
        let alpha0 = world2.snapshot(Instant::now(), "alpha").unwrap();
        let beta0 = world2.snapshot(Instant::now(), "beta").unwrap();
        let alpha_center = body_center(alpha0.body_box, 240.0);
        let t = Instant::now();
        world2.pointer_down_at("alpha", alpha_center, t);
        world2.pointer_move_at(
            "alpha",
            (alpha_center.0 + 100.0, alpha_center.1),
            t + Duration::from_millis(20),
        );
        world2.pointer_move_at(
            "alpha",
            (alpha_center.0 + 200.0, alpha_center.1),
            t + Duration::from_millis(40),
        );
        world2.pointer_move_at(
            "alpha",
            (alpha_center.0 + 300.0, alpha_center.1),
            t + Duration::from_millis(60),
        );
        world2.pointer_up_at(
            "alpha",
            (alpha_center.0 + 300.0, alpha_center.1),
            t + Duration::from_millis(60),
        );
        wait_until_for(
            "collision moves or lifts beta",
            Duration::from_secs(5),
            &mut || {
                world2.snapshot(Instant::now(), "beta").is_some_and(|beta| {
                    beta.flying
                        || (beta.body_box.0 - beta0.body_box.0).abs() > 0.5
                        || (beta.body_box.1 - beta0.body_box.1).abs() > 0.5
                })
            },
        );
        let beta_after = world2.snapshot(Instant::now(), "beta").unwrap();
        assert!(
            beta_after.flying
                || beta_after.body_box.0 > beta0.body_box.0 + 0.5
                || beta_after.body_box.1 > beta0.body_box.1 + 0.5,
            "beta should be pushed/lifted by collision: before={:?} after={:?}",
            beta0.body_box,
            beta_after.body_box
        );
        drop(world2);
        wait_until("collide pet layers disappear", || {
            count_layers(super::NAMESPACE) == 0
        });
        drop(_env_user2);
        drop(_env_xdg2);
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&base2);
    }

    /// 真机验收（手动）：桌宠窗口固定占满主输出（原点 0,0），指针局部坐标就是屏幕全局坐标；
    /// 位置与镜像/倾斜/挤压合并进同一个 GtkFixed 子变换，朝向变化后图片仍停在 body_offset。
    /// `BOT_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets just test-live live_pet_pointer_coords`
    #[test]
    #[ignore]
    fn live_pet_pointer_coords() {
        crate::logging::init();
        let assets_dir = match std::env::var("BOT_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set BOT_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() {
            eprintln!("skipped: niri is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) = crate::test_ui::registered_application(
                "org.botglance.App.M9Test.LivePointerCoords",
            ) else {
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
                live_pet_pointer_coords_body(&app, screen, &assets_dir);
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

    fn picture_translation(instance: &super::PetInstance) -> Option<(f64, f64)> {
        let transform = instance.fixed.child_transform(&instance.picture)?;
        let (_, _, _, _, dx, dy) = transform.to_2d();
        Some((f64::from(dx), f64::from(dy)))
    }

    fn live_pet_pointer_coords_body(app: &gtk4::Application, screen: (i32, i32), assets_dir: &str) {
        let base = empty_temp_dir("live-pet-pointer-coords");
        let user_root = base.join("user");
        std::fs::create_dir_all(&user_root).expect("create user root");
        write_live_user_config(
            &user_root,
            r#"[{
                "id": "main", "name": "默认", "size": 300, "display": "both",
                "position": {"corner": "top-left", "marginX": 200, "marginY": 180}
            }]"#,
        );
        let xdg = base.join("xdg");
        let config_dir = xdg.join("bot-glance");
        std::fs::create_dir_all(&config_dir).expect("create config dir");
        std::fs::write(
            config_dir.join("config.toml"),
            format!("[pet]\nenabled = true\nlayer = \"overlay\"\nassets_dir = \"{assets_dir}\"\n"),
        )
        .expect("write isolated config");
        let _env_user = EnvGuard::set("DSH_PET_DATA_DIR", &user_root);
        let _env_xdg = EnvGuard::set("XDG_CONFIG_HOME", &xdg);
        let mut config = Config::default();
        config.pet.enabled = true;
        config.pet.assets_dir = assets_dir.to_owned();
        config.pet.layer = "overlay".to_owned();
        let world = super::PetWorld::try_start(app, &config, screen)
            .expect("PetWorld starts for pointer coordinates");
        wait_until("pointer coords pet layer maps", || {
            count_layers(super::NAMESPACE) >= 1
        });
        pump(Duration::from_millis(500));
        let instance = world.find("main").expect("main instance");
        let layout0 = instance.layout.borrow().clone();
        assert_eq!(layout0.window_pos, (0, 0));
        assert_eq!(
            layout0.window_size,
            (f64::from(screen.0), f64::from(screen.1)),
            "the pet window fills the primary output"
        );
        assert_eq!(instance.window.margin(Edge::Left), 0);
        assert_eq!(instance.window.margin(Edge::Top), 0);
        wait_until_for(
            "initial picture transform is painted",
            Duration::from_secs(3),
            &mut || picture_translation(&instance) == Some(layout0.body_offset),
        );
        let local = (layout0.hit_rect.x + 10.0, layout0.hit_rect.y + 10.0);
        assert_eq!(
            instance.pointer_global(local),
            local,
            "full-output window at (0,0): local pointer coordinates are screen coordinates"
        );

        // 移动角色只改窗口内图片偏移，窗口原点保持 (0,0)、指针坐标不受窗口移动影响。
        let initial = world.snapshot(Instant::now(), "main").expect("snapshot");
        let target = (initial.body_box.0 + 120.0, initial.body_box.1 + 60.0);
        instance.set_body_box(target.0, target.1);
        let layout1 = instance.layout.borrow().clone();
        assert_eq!(layout1.window_pos, (0, 0));
        assert_eq!(layout1.body_box, target);
        assert_eq!(layout1.body_offset, target);
        assert_eq!(instance.window.margin(Edge::Left), 0);
        assert_eq!(instance.window.margin(Edge::Top), 0);
        wait_until_for(
            "picture transform follows body offset",
            Duration::from_secs(3),
            &mut || picture_translation(&instance) == Some(target),
        );
        wait_until_for(
            "input region follows the hit box",
            Duration::from_secs(3),
            &mut || {
                instance
                    .applied_region
                    .borrow()
                    .contains(&super::geometry::hit_rect_i32(&layout1.hit_rect))
            },
        );
        assert_eq!(instance.pointer_global(local), local);

        // 视觉变换（镜像/倾斜/挤压）必须与位置偏移合并，不能把图片打回窗口左上角。
        instance.anim.borrow_mut().facing = Facing::Right;
        instance.apply_visual_transform(Instant::now());
        let transform = instance
            .fixed
            .child_transform(&instance.picture)
            .expect("visual transform is set");
        let (xx, _, _, _, dx, dy) = transform.to_2d();
        assert!(xx < 0.0, "facing right mirrors the picture: xx={xx}");
        assert!(
            (f64::from(dx) - (target.0 + layout1.body_size.0)).abs() < 1.0
                && (f64::from(dy) - target.1).abs() < 1.0,
            "mirror keeps the body offset: dx={dx} dy={dy} target={target:?}"
        );
        instance.anim.borrow_mut().facing = Facing::Left;
        instance.apply_visual_transform(Instant::now());
        assert_eq!(picture_translation(&instance), Some(target));

        drop(instance);
        drop(world);
        wait_until("pointer coords pet layer disappears", || {
            count_layers(super::NAMESPACE) == 0
        });
        drop(_env_user);
        drop(_env_xdg);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 真机验收（手动）：右键菜单弹在角色点击位置附近，而不是按整屏窗口边角弹。
    /// `BOT_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets just test-live live_pet_menu_position`
    #[test]
    #[ignore]
    fn live_pet_menu_position() {
        crate::logging::init();
        let assets_dir = match std::env::var("BOT_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set BOT_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) =
                crate::test_ui::registered_application("org.botglance.App.M9Test.LiveMenuPos")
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
                live_pet_menu_position_body(&app, screen, &assets_dir);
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

    fn live_pet_menu_position_body(app: &gtk4::Application, screen: (i32, i32), assets_dir: &str) {
        let base = empty_temp_dir("live-pet-menu-pos");
        let user_root = base.join("user");
        std::fs::create_dir_all(&user_root).expect("create user root");
        write_live_user_config(
            &user_root,
            r#"[{
                "id": "main", "name": "默认", "size": 300, "display": "both",
                "position": {"corner": "top-right", "marginX": 24, "marginY": 100}
            }]"#,
        );
        let xdg = base.join("xdg");
        let config_dir = xdg.join("bot-glance");
        std::fs::create_dir_all(&config_dir).expect("create config dir");
        std::fs::write(
            config_dir.join("config.toml"),
            format!("[pet]\nenabled = true\nlayer = \"overlay\"\nassets_dir = \"{assets_dir}\"\n"),
        )
        .expect("write isolated config");
        let _env_user = EnvGuard::set("DSH_PET_DATA_DIR", &user_root);
        let _env_xdg = EnvGuard::set("XDG_CONFIG_HOME", &xdg);
        let mut config = Config::default();
        config.pet.enabled = true;
        config.pet.assets_dir = assets_dir.to_owned();
        config.pet.layer = "overlay".to_owned();
        let world = super::PetWorld::try_start(app, &config, screen)
            .expect("PetWorld starts for menu position");
        wait_until("menu position pet layer maps", || {
            count_layers(super::NAMESPACE) >= 1
        });
        pump(Duration::from_millis(500));
        let instance = world.find("main").expect("main instance");
        let layout = instance.layout.borrow().clone();
        let body = layout.body_box;
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&shots).expect("create screenshot directory");
        let before = shots.join("pet-menu-pos-before.png");
        grab((0, 0), screen, &before);
        let (hx, hy, hw, hh) = super::geometry::hit_rect_i32(&layout.hit_rect);
        let local = (hx as f64 + hw as f64 / 2.0, hy as f64 + hh as f64 / 2.0);
        instance.popup_menu_at(local);
        pump(Duration::from_millis(500));
        let after = shots.join("pet-menu-pos-after.png");
        grab((0, 0), screen, &after);
        let (bp, width, height) = read_pixels(&before);
        let (ap, width_after, height_after) = read_pixels(&after);
        assert_eq!((width, height), (width_after, height_after));
        let scale_x = width as f64 / f64::from(screen.0);
        let scale_y = height as f64 / f64::from(screen.1);
        // 排除角色包围盒（动画帧会变），剩余变化像素就是菜单弹层。
        let bx0 = ((body.0 - 20.0) * scale_x).floor().max(0.0) as usize;
        let by0 = ((body.1 - 20.0) * scale_y).floor().max(0.0) as usize;
        let bx1 = (((body.0 + 300.0 + 20.0) * scale_x).ceil() as usize).min(width);
        let by1 = (((body.1 + 300.0 * 9.0 / 16.0 + 20.0) * scale_y).ceil() as usize).min(height);
        let mut bounds: Option<(usize, usize, usize, usize)> = None;
        let mut changed = 0usize;
        for y in 0..height {
            for x in 0..width {
                if (bx0..bx1).contains(&x) && (by0..by1).contains(&y) {
                    continue;
                }
                let offset = (y * width + x) * 3;
                let diff = (0..3).any(|c| bp[offset + c].abs_diff(ap[offset + c]) > 12);
                if diff {
                    changed += 1;
                    bounds = Some(match bounds {
                        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                        None => (x, y, x, y),
                    });
                }
            }
        }
        let (x0, y0, x1, y1) = bounds.expect("opening the menu should change pixels");
        assert!(
            changed > 500,
            "menu should cover a visible area, only {changed}px changed"
        );
        let menu = (
            x0 as f64 / scale_x,
            y0 as f64 / scale_y,
            x1 as f64 / scale_x,
            y1 as f64 / scale_y,
        );
        let click = (
            f64::from(layout.window_pos.0) + local.0,
            f64::from(layout.window_pos.1) + local.1,
        );
        let dx = if click.0 < menu.0 {
            menu.0 - click.0
        } else if click.0 > menu.2 {
            click.0 - menu.2
        } else {
            0.0
        };
        let dy = if click.1 < menu.1 {
            menu.1 - click.1
        } else if click.1 > menu.3 {
            click.1 - menu.3
        } else {
            0.0
        };
        eprintln!(
            "menu position: click={click:?} window={:?} body={body:?} menu={menu:?} changed={changed}",
            layout.window_pos
        );
        assert!(
            dx.hypot(dy) <= 240.0,
            "menu should open near the click, got menu={menu:?} distance={:.1}px",
            dx.hypot(dy)
        );
        drop(instance);
        drop(world);
        wait_until("menu position pet layer disappears", || {
            count_layers(super::NAMESPACE) == 0
        });
        drop(_env_user);
        drop(_env_xdg);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 真机验收（手动）：右键菜单构建与动作点播、睡觉/起来菜单闸门与拒绝台词、关于署名、
    /// `--toggle-prompt`/菜单/文件拖放打开快捷输入面板、pet 模式提醒条与点击直达会话。
    /// `BOT_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets just test-live live_pet_menu`
    #[test]
    #[ignore]
    fn live_pet_menu_prompt_toast() {
        crate::logging::init();
        let assets_dir = match std::env::var("BOT_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set BOT_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) =
                crate::test_ui::registered_application("org.botglance.App.M9Test.LiveMenu")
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
                live_pet_menu_prompt_toast_body(&app, screen, &assets_dir);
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

    fn live_pet_menu_prompt_toast_body(
        app: &gtk4::Application,
        screen: (i32, i32),
        assets_dir: &str,
    ) {
        const REFUSE_TEXTS: [&str; 3] = [
            "我在睡觉，别烦我……",
            "唔……让我再睡一会儿。",
            "呼……呼……（装作没听见）",
        ];
        let base = empty_temp_dir("live-pet-menu");
        let user_root = base.join("user");
        std::fs::create_dir_all(&user_root).expect("create user root");
        write_live_user_config(
            &user_root,
            r#"[{
                "id": "main", "name": "默认", "size": 300, "display": "both",
                "position": {"corner": "top-left", "marginX": 200, "marginY": 180}
            }]"#,
        );
        let xdg = base.join("xdg");
        let config_dir = xdg.join("bot-glance");
        std::fs::create_dir_all(&config_dir).expect("create config dir");
        let config_path = config_dir.join("config.toml");
        std::fs::write(&config_path, "[pet]\nenabled = true\nlayer = \"overlay\"\n")
            .expect("write config");
        let _env_user = EnvGuard::set("DSH_PET_DATA_DIR", &user_root);
        let _env_xdg = EnvGuard::set("XDG_CONFIG_HOME", &xdg);
        let mut config = Config::default();
        config.pet.enabled = true;
        config.pet.assets_dir = assets_dir.to_owned();
        config.pet.layer = "overlay".to_owned();
        config.widget.done_toast_secs = 1;

        let open_main_calls = std::rc::Rc::new(Cell::new(0u32));
        let reconnect_calls = std::rc::Rc::new(Cell::new(0u32));
        let submitted = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let opened_sessions = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let actions = crate::widget::Actions {
            open_main: {
                let calls = std::rc::Rc::clone(&open_main_calls);
                std::rc::Rc::new(move || calls.set(calls.get() + 1))
            },
            reconnect: {
                let calls = std::rc::Rc::clone(&reconnect_calls);
                std::rc::Rc::new(move || calls.set(calls.get() + 1))
            },
            submit_prompt: {
                let submitted = std::rc::Rc::clone(&submitted);
                std::rc::Rc::new(move |prompt, paths| {
                    submitted.borrow_mut().push((prompt, paths));
                    Ok(())
                })
            },
            new_chat: std::rc::Rc::new(|| {}),
            ds_bot_bound: std::rc::Rc::new(|| false),
            open_backend_window: {
                let sessions = std::rc::Rc::clone(&opened_sessions);
                std::rc::Rc::new(move |target| {
                    sessions
                        .borrow_mut()
                        .push(target.conversation_id.unwrap_or_default())
                })
            },
            ..crate::widget::Actions::stub()
        };
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&shots).expect("create screenshot directory");

        let world = super::PetWorld::try_start_with(app, &config, screen, actions)
            .expect("PetWorld starts for menu test");
        wait_until("menu pet layer maps", || {
            count_layers(super::NAMESPACE) >= 1
        });
        pump(Duration::from_millis(500));
        assert_eq!(
            count_layers("bot-glance-widget"),
            0,
            "pet mode no longer creates the floating badge"
        );
        let instance = world.find("main").expect("main instance");
        // GTK 侧确认 install_file_drop 真的在命中区上挂了两个 DropTarget（FileList + uri-list）。
        let controllers = instance.fixed.observe_controllers();
        let drop_targets = (0..controllers.n_items())
            .filter_map(|index| controllers.item(index))
            .filter(|object| object.is::<gtk4::DropTarget>())
            .count();
        assert!(
            drop_targets >= 2,
            "install_smart_drop should attach drop targets to the pet hit area, got {drop_targets}"
        );

        // ①b 右键菜单守卫：按压/拖拽中与松手 100ms 内不弹菜单（不注册 SimpleAction）。
        let guard_center = body_center(
            world.snapshot(Instant::now(), "main").unwrap().body_box,
            300.0,
        );
        let guard_t = Instant::now();
        world.pointer_down_at("main", guard_center, guard_t);
        instance.popup_menu();
        assert!(
            instance
                .window
                .activate_action("pet-menu.item-0", None)
                .is_err(),
            "right-click menu must stay closed while the pointer is pressed"
        );
        world.pointer_up_at("main", guard_center, guard_t + Duration::from_millis(10));

        // ① 菜单构建：原生子集按固定顺序出现，动作树包含待机/移动等子组。
        let tree = world.menu_tree_for("main").expect("menu tree");
        let labels = crate::pet::menu::top_level_labels(&tree);
        assert_eq!(
            labels,
            [
                crate::i18n::t("pa.menu.open_main"),
                crate::i18n::t("pa.menu.prompt"),
                crate::i18n::t("pa.menu.reconnect"),
                crate::i18n::t("pa.menu.show_balance"),
                crate::i18n::t("pa.menu.anim"),
                crate::i18n::t("pa.menu.sleep"),
                crate::i18n::t("pa.menu.home"),
                crate::i18n::t("pa.menu.reload"),
                crate::i18n::t("pa.menu.about"),
                crate::i18n::t("pa.menu.quit"),
            ]
        );
        let turn_leaf = find_menu_leaf(&tree, "东张西望").expect("turn leaf in anim tree");
        let seq_before = world.snapshot(Instant::now(), "main").unwrap().seq;
        assert!(world.run_menu_leaf("main", &turn_leaf));
        let played = world.snapshot(Instant::now(), "main").unwrap();
        assert_eq!(played.anim, "东张西望");
        assert!(played.once);
        assert_eq!(played.seq, seq_before, "playOnce 不带 bumpSeq");
        pump(Duration::from_millis(300));

        // ② 关于：记录署名与许可文本。
        let about_leaf =
            find_menu_leaf(&tree, &crate::i18n::t("pa.menu.about")).expect("about leaf");
        assert!(world.run_menu_leaf("main", &about_leaf));
        let about = world.snapshot(Instant::now(), "main").unwrap();
        let about_text = about.last_about.expect("about text recorded");
        let expected_args = [
            ("version", crate::pet::download::DSH_PET_VERSION),
            ("url", "https://github.com/PC2005-cloud/dsh-pet"),
        ];
        assert_eq!(about_text, crate::pet::menu::about_text());
        assert_eq!(
            about_text,
            crate::i18n::t_args_in(
                crate::i18n::Locale::ZhCn,
                "pa.about.attribution",
                &expected_args,
            )
        );
        let english_about = crate::i18n::t_args_in(
            crate::i18n::Locale::En,
            "pa.about.attribution",
            &expected_args,
        );
        for needle in [
            "dsh-pet",
            "https://github.com/PC2005-cloud/dsh-pet",
            "MIT",
            "CC BY-NC-SA 4.0",
            "not distributed",
        ] {
            assert!(
                english_about.contains(needle),
                "missing {needle:?} in {english_about:?}"
            );
        }

        // ②b 回到初始位置：先拖动留下位置记录，再 home 清掉并回角落锚点。
        let before_move = world.snapshot(Instant::now(), "main").unwrap();
        let move_center = body_center(before_move.body_box, 300.0);
        let t = Instant::now();
        world.pointer_down_at("main", move_center, t);
        world.pointer_move_at(
            "main",
            (move_center.0 + 25.0, move_center.1),
            t + Duration::from_millis(10),
        );
        pump(Duration::from_millis(240));
        pump(Duration::from_millis(320));
        world.pointer_up_at(
            "main",
            (move_center.0 + 25.0, move_center.1),
            Instant::now(),
        );
        let moved = world.snapshot(Instant::now(), "main").unwrap();
        assert!(
            moved.body_box.0 > before_move.body_box.0 + 5.0,
            "drag should move the pet before home: {:?} -> {:?}",
            before_move.body_box,
            moved.body_box
        );
        let document: toml::Value =
            toml::from_str(&std::fs::read_to_string(&config_path).expect("read config"))
                .expect("parse config");
        assert!(document["pet"]["positions"]["main"]["x"].is_integer());
        let home_leaf = find_menu_leaf(&tree, &crate::i18n::t("pa.menu.home")).expect("home leaf");
        assert!(world.run_menu_leaf("main", &home_leaf));
        let home = world.snapshot(Instant::now(), "main").unwrap();
        let expected_home = super::anchor_body(
            300.0,
            &super::PositionSpec {
                corner: Corner::TopLeft,
                margin_x: 200.0,
                margin_y: 180.0,
            },
            screen,
        );
        assert!((home.body_box.0 - expected_home.0).abs() < 0.5);
        assert!((home.body_box.1 - expected_home.1).abs() < 0.5);
        let document: toml::Value =
            toml::from_str(&std::fs::read_to_string(&config_path).expect("read config"))
                .expect("parse cleared config");
        assert!(document["pet"].get("positions").is_none());
        assert_eq!(document["pet"]["enabled"].as_bool(), Some(true));

        // ③ 睡觉 / 起来与睡眠菜单闸门。
        let sleep_leaf =
            find_menu_leaf(&tree, &crate::i18n::t("pa.menu.sleep")).expect("sleep leaf");
        assert!(world.run_menu_leaf("main", &sleep_leaf));
        let sleeping = world.snapshot(Instant::now(), "main").unwrap();
        assert_eq!(sleeping.sleep_phase, Some(super::sleep::SleepPhase::Start));
        assert_eq!(sleeping.anim, "睡觉-开始");
        assert!(sleeping.whisper.is_some());
        wait_until_for(
            "menu sleep advances to loop",
            Duration::from_secs(20),
            &mut || {
                world
                    .snapshot(Instant::now(), "main")
                    .is_some_and(|snapshot| {
                        snapshot.sleep_phase == Some(super::sleep::SleepPhase::Loop)
                    })
            },
        );
        let looped = world.snapshot(Instant::now(), "main").unwrap();
        assert_eq!(looped.anim, "睡觉-循环");
        let sleeping_tree = world.menu_tree_for("main").unwrap();
        assert!(
            crate::pet::menu::top_level_labels(&sleeping_tree)
                .contains(&crate::i18n::t("pa.menu.wake")),
            "sleeping menu should show wake"
        );
        // 睡着时点播动画：被拒并弹拒绝台词，不改动画。
        let refused_leaf = find_menu_leaf(&sleeping_tree, "东张西望").expect("turn leaf");
        assert!(world.run_menu_leaf("main", &refused_leaf));
        let refused = world.snapshot(Instant::now(), "main").unwrap();
        assert_eq!(refused.anim, "睡觉-循环");
        assert!(
            refused
                .whisper
                .as_deref()
                .is_some_and(|text| REFUSE_TEXTS.contains(&text)),
            "refusal text was {:?}",
            refused.whisper
        );
        assert_eq!(refused.bubble_slot, super::bubble::BubbleSlot::Whisper);
        assert_eq!(refused.bubble_text, refused.whisper);
        let wake_leaf =
            find_menu_leaf(&sleeping_tree, &crate::i18n::t("pa.menu.wake")).expect("wake leaf");
        assert!(world.run_menu_leaf("main", &wake_leaf));
        let waking = world.snapshot(Instant::now(), "main").unwrap();
        assert_eq!(waking.sleep_phase, Some(super::sleep::SleepPhase::End));
        assert_eq!(waking.anim, "睡觉-起来");
        wait_until_for(
            "menu wake returns to random chain",
            Duration::from_secs(20),
            &mut || {
                world
                    .snapshot(Instant::now(), "main")
                    .is_some_and(|snapshot| snapshot.sleep_phase.is_none())
            },
        );

        // ④ 快捷输入：--toggle-prompt / 菜单入口 / 文件拖放都在 pet 模式可用。
        let prompt_mapped = || {
            niri_json("layers").as_array().is_some_and(|layers| {
                layers
                    .iter()
                    .any(|layer| layer["namespace"] == "bot-glance-prompt")
            })
        };
        // 走 main.rs 的 --toggle-prompt 命令分发：PET 是唯一宿主时由 PetWorld 开合面板。
        crate::COMPANION.with(|slot| {
            *slot.borrow_mut() = Some(crate::Companion::Pet(std::rc::Rc::clone(&world)))
        });
        crate::dispatch(app, crate::Command::TogglePrompt);
        wait_until("pet prompt panel maps via --toggle-prompt", &prompt_mapped);
        let prompt_layer = niri_json("layers")
            .as_array()
            .and_then(|layers| {
                layers
                    .iter()
                    .find(|layer| layer["namespace"] == "bot-glance-prompt")
                    .cloned()
            })
            .expect("prompt layer");
        assert_eq!(prompt_layer["keyboard_interactivity"], "OnDemand");
        let prompt_shot = shots.join("pet-menu-prompt.png");
        grab((0, 0), screen, &prompt_shot);
        crate::dispatch(app, crate::Command::TogglePrompt);
        crate::COMPANION.with(|slot| *slot.borrow_mut() = None);
        wait_until("pet prompt panel hides on toggle", || !prompt_mapped());

        // 走真实右键菜单构建 + SimpleAction 激活（item-1 是「快捷输入」）。
        instance.popup_menu();
        {
            let layout = instance.layout.borrow().clone();
            let (hx, hy, hw, hh) = super::geometry::hit_rect_i32(&layout.hit_rect);
            let slot = instance.menu_popup.borrow();
            let popover = slot.as_ref().expect("popup menu should exist");
            let (has_point, rect) = popover.pointing_to();
            assert!(
                has_point,
                "pet menu must point at the pet, not at the padded window corner"
            );
            assert_eq!(
                (rect.x(), rect.y()),
                (hx + hw / 2, hy + hh / 2),
                "pet menu pointing rect should be the hit box center"
            );
        }
        instance
            .window
            .activate_action("pet-menu.item-1", None)
            .expect("popup menu should register the prompt SimpleAction");
        wait_until(
            "pet prompt panel maps via popup SimpleAction",
            &prompt_mapped,
        );
        if let Some(popover) = instance.menu_popup.borrow().as_ref() {
            popover.popdown();
        }
        world.toggle_prompt();
        wait_until("pet prompt panel hides again", || !prompt_mapped());

        // 文件拖入：DropTarget 回调调用与 handle_file_drop 相同的入口。
        let dropped_file = base.join("drop-me.txt");
        std::fs::write(&dropped_file, "hello").expect("write drop file");
        instance.handle_file_drop(vec![dropped_file.clone()]);
        wait_until("pet prompt panel maps with dropped path", &prompt_mapped);
        let host = world
            .prompt_host_for_test()
            .expect("prompt host was created");
        assert!(
            host.paths_for_test().contains(&dropped_file),
            "dropped path should be attached to the prompt panel"
        );
        world.toggle_prompt();
        wait_until("pet prompt panel hides after drop", || !prompt_mapped());

        // ⑤ 提醒条：pet 模式仍出现，点击走 open_session，Done 按 done_toast_secs 自动隐藏。
        let toast_mapped = || {
            niri_json("layers").as_array().is_some_and(|layers| {
                layers.iter().any(|layer| {
                    layer["namespace"] == "bot-glance-toast"
                        && layer["keyboard_interactivity"] == "None"
                })
            })
        };
        world.on_session_event(&SessionEvent::NeedsInput {
            session_id: "s-pet-toast".to_owned(),
            title: Some("修个 bug".to_owned()),
            summary: "用哪个方案？".to_owned(),
        });
        wait_until("pet toast maps", &toast_mapped);
        let toast_shot = shots.join("pet-menu-toast.png");
        grab((0, 0), screen, &toast_shot);
        let toast_host = world.ensure_toast_host();
        toast_host.activate_for_test();
        assert_eq!(
            opened_sessions.borrow().as_slice(),
            ["s-pet-toast".to_owned()],
            "toast click opens the session via shared actions"
        );
        world.on_session_event(&SessionEvent::Removed {
            session_id: "s-pet-toast".to_owned(),
        });
        wait_until("pet toast hides when session removed", || !toast_mapped());

        world.on_session_event(&SessionEvent::Done {
            session_id: "s-pet-done".to_owned(),
            title: Some("完成了".to_owned()),
        });
        wait_until("pet done toast maps", &toast_mapped);
        wait_until_for(
            "pet done toast fades by itself",
            Duration::from_secs(5),
            &mut || !toast_mapped(),
        );

        drop(instance);
        drop(world);
        wait_until("menu pet layer disappears", || {
            count_layers(super::NAMESPACE) == 0
        });
        assert!(
            crate::test_ui::webkit_processes().is_empty(),
            "pet mode never starts WebKit"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 真机验收（手动）：六档工作状态与气泡、文本/任务优先、终态收气泡、气泡点击跳会话、
    /// 睡眠忽略状态、本地 say/whisper、四态回退切换与空闲回随机链。
    /// `BOT_GLANCE_TEST_PET_ASSETS=/path/to/dsh-pet/assets just test-live live_pet_work_status`
    #[test]
    #[ignore]
    fn live_pet_work_status() {
        crate::logging::init();
        let assets_dir = match std::env::var("BOT_GLANCE_TEST_PET_ASSETS") {
            Ok(value) if !value.trim().is_empty() => value,
            _ => {
                eprintln!("skipped: set BOT_GLANCE_TEST_PET_ASSETS");
                return;
            }
        };
        if !niri_available() || !grim_available() {
            eprintln!("skipped: niri or grim is unavailable");
            return;
        }
        let _ = crate::test_ui::on_gtk_thread(move || {
            let Some(app) =
                crate::test_ui::registered_application("org.botglance.App.M9Test.LiveWorkStatus")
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
                live_pet_work_status_body(&app, screen, &assets_dir);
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

    fn inject_work_event(
        world: &super::PetWorld,
        session_id: &str,
        event_type: &str,
        seq: u64,
        data: serde_json::Value,
    ) {
        let meta = SessionMeta {
            session_id: session_id.to_owned(),
            origin: None,
            delegation_depth: None,
        };
        world.on_work_msg(&WorkStreamMsg::Event(WorkEvent {
            session_id: session_id.to_owned(),
            meta,
            event_type: event_type.to_owned(),
            seq,
            data,
        }));
    }

    fn live_pet_work_status_body(app: &gtk4::Application, screen: (i32, i32), assets_dir: &str) {
        const THINK_TEXTS: [&str; 3] = [
            "正在认真想下一步呢",
            "让我整理一下思路~",
            "正在梳理接下来要做什么",
        ];
        const WORK_TEXTS: [&str; 3] = [
            "正在处理任务呢",
            "这一步正在进行中哦",
            "正在继续干活呢，别打扰我~",
        ];
        const RESULT_TEXTS: [&str; 2] = ["这一步处理好啦，接着看下一步", "搞定一步，继续看看哦~"];
        const WAIT_TEXTS: [&str; 3] = [
            "需要你确认一下呢",
            "这里要等你看一下哦",
            "轮到你来决定啦，等你~",
        ];
        const SUCCESS_TEXTS: [&str; 2] = ["这一轮搞定啦，真棒！", "任务完成咯，可以摸鱼啦~"];
        const ERROR_TEXTS: [&str; 3] = [
            "这一步好像没跑通呢",
            "刚才的操作遇到点问题哦",
            "这里卡了一下，再等等你呢",
        ];
        const WHISPER_ANIMS: [&str; 3] = [
            "碎碎念-擦桌碎碎念",
            "碎碎念-发呆碎碎念",
            "碎碎念-对屏碎碎念",
        ];

        let base = empty_temp_dir("live-pet-work-status");
        let user_root = base.join("user");
        std::fs::create_dir_all(&user_root).expect("create user root");
        let _env_guard = EnvGuard::set("DSH_PET_DATA_DIR", &user_root);
        let mut config = Config::default();
        config.pet.enabled = true;
        config.pet.assets_dir = assets_dir.to_owned();
        config.pet.layer = "overlay".to_owned();
        let opened_sessions = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let actions = crate::widget::Actions {
            open_main: std::rc::Rc::new(|| {}),
            reconnect: std::rc::Rc::new(|| {}),
            submit_prompt: std::rc::Rc::new(|_, _| Ok(())),
            new_chat: std::rc::Rc::new(|| {}),
            ds_bot_bound: std::rc::Rc::new(|| false),
            open_backend_window: {
                let opened_sessions = std::rc::Rc::clone(&opened_sessions);
                std::rc::Rc::new(move |target| {
                    opened_sessions
                        .borrow_mut()
                        .push(target.conversation_id.unwrap_or_default())
                })
            },
            ..crate::widget::Actions::stub()
        };
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/live-shots");
        std::fs::create_dir_all(&shots).expect("create screenshot directory");

        let world = super::PetWorld::try_start_with(app, &config, screen, actions)
            .expect("PetWorld starts for work status test");
        wait_until("work status pet layer maps", || {
            count_layers(super::NAMESPACE) >= 1
        });
        pump(Duration::from_millis(500));
        let snapshot_of = |world: &super::PetWorld| {
            world
                .snapshot(Instant::now(), "main")
                .expect("main instance snapshot")
        };
        let initial = snapshot_of(&world);
        assert_eq!(initial.anim, "待机呼吸休闲");
        assert_eq!(initial.work_state, None);
        assert_eq!(initial.bubble_slot, BubbleSlot::None);
        let layout = super::layout_for(
            462.0,
            anchor_body(462.0, &PositionSpec::default(), screen),
            screen,
        );
        assert!(
            world.describe().contains("work_mode=observe"),
            "describe should report observe mode: {}",
            world.describe()
        );

        // ① 六档状态：turn/start + user/message -> thinking，然后 waiting -> working -> result
        // -> success（终态需 1.5s 完成闸）。
        inject_work_event(&world, "s1", "turn/start", 1, json!({}));
        inject_work_event(
            &world,
            "s1",
            "user/message",
            2,
            json!({"source": {"kind": "user"}}),
        );
        let thinking = snapshot_of(&world);
        assert_eq!(thinking.work_state, Some(WorkState::Thinking));
        assert_eq!(thinking.anim, "工作状态-思考冒泡");
        assert!(!thinking.once, "non-terminal single candidate loops");
        assert_eq!(thinking.bubble_slot, BubbleSlot::Work);
        assert!(
            thinking
                .bubble_text
                .as_deref()
                .is_some_and(|text| THINK_TEXTS.contains(&text)),
            "thinking bubble text was {:?}",
            thinking.bubble_text
        );
        wait_until_for(
            "work bubble renders and joins the input region",
            Duration::from_secs(3),
            &mut || {
                let snapshot = snapshot_of(&world);
                snapshot.bubble_visible
                    && snapshot.bubble_rect.is_some()
                    && snapshot.input_region_rects.len() == 2
            },
        );
        let bubble_snapshot = snapshot_of(&world);
        let bubble_rect = bubble_snapshot
            .bubble_rect
            .expect("work bubble has an allocated rect");
        assert!(
            bubble_rect.0 >= 0
                && bubble_rect.1 >= 0
                && bubble_rect.0 + bubble_rect.2 <= bubble_snapshot.window_size.0
                && bubble_rect.1 + bubble_rect.3 <= bubble_snapshot.window_size.1,
            "bubble rect {bubble_rect:?} should stay inside window {:?}",
            bubble_snapshot.window_size
        );
        assert_eq!(
            bubble_snapshot.input_region_rects[0],
            super::geometry::hit_rect_i32(&layout.hit_rect)
        );
        assert_eq!(bubble_snapshot.input_region_rects[1], bubble_rect);
        assert!(world.describe().contains("work_state=thinking"));

        inject_work_event(
            &world,
            "s1",
            "tool/call",
            3,
            json!({"name": "ask_user_question"}),
        );
        let waiting = snapshot_of(&world);
        assert_eq!(waiting.work_state, Some(WorkState::Waiting));
        assert_eq!(waiting.anim, "工作状态-原地踱步张望");
        assert!(
            waiting
                .bubble_text
                .as_deref()
                .is_some_and(|text| WAIT_TEXTS.contains(&text)),
            "waiting bubble text was {:?}",
            waiting.bubble_text
        );

        inject_work_event(
            &world,
            "s1",
            "tool/call",
            4,
            json!({"name": "pwsh", "arguments": ""}),
        );
        let working = snapshot_of(&world);
        assert_eq!(working.work_state, Some(WorkState::Working));
        assert_eq!(working.anim, "工作状态-忙碌点按");
        assert!(
            working
                .bubble_text
                .as_deref()
                .is_some_and(|text| WORK_TEXTS.contains(&text)),
            "working bubble text was {:?}",
            working.bubble_text
        );

        // working -> result 有 5s 发布去抖：pump 到补写时间点后出现。
        inject_work_event(&world, "s1", "tool/result", 5, json!({"callId": "r1"}));
        wait_until_for(
            "working -> result publishes after debounce",
            Duration::from_secs(8),
            &mut || snapshot_of(&world).work_state == Some(WorkState::Result),
        );
        let result = snapshot_of(&world);
        assert_eq!(result.anim, "工作状态-清点归档");
        assert!(
            result
                .bubble_text
                .as_deref()
                .is_some_and(|text| RESULT_TEXTS.contains(&text)),
            "result bubble text was {:?}",
            result.bubble_text
        );

        inject_work_event(
            &world,
            "s1",
            "turn/end",
            6,
            json!({"reason": {"kind": "completed"}}),
        );
        wait_until_for(
            "success publishes after completion settle",
            Duration::from_secs(5),
            &mut || snapshot_of(&world).work_state == Some(WorkState::Success),
        );
        let success = snapshot_of(&world);
        assert_eq!(success.anim, "工作状态-雀跃庆祝");
        assert!(success.once, "terminal animation plays once");
        assert_eq!(success.bubble_slot, BubbleSlot::WorkTerminal);
        assert_eq!(success.work_session_id.as_deref(), Some("s1"));
        assert!(
            success
                .bubble_text
                .as_deref()
                .is_some_and(|text| SUCCESS_TEXTS.contains(&text)),
            "success bubble text was {:?}",
            success.bubble_text
        );
        assert!(success.bubble_clickable);
        pump(Duration::from_millis(200));
        let work_shot = shots.join("pet-work-bubble.png");
        grab(success.window_pos, success.window_size, &work_shot);
        assert_eq!(
            opened_sessions.borrow().as_slice().len(),
            0,
            "bubble click is the only way to open the session"
        );
        assert!(world.click_bubble_at("main", Instant::now()));
        assert_eq!(
            opened_sessions.borrow().as_slice(),
            ["s1".to_owned()],
            "work bubble click opens the session via shared actions"
        );

        // 终态气泡自动收起（10s 定时器 / 5s 会话清理任一先到），输入区恢复仅命中框。
        wait_until_for(
            "terminal bubble hides by itself",
            Duration::from_secs(12),
            &mut || snapshot_of(&world).bubble_slot == BubbleSlot::None,
        );
        let hidden = snapshot_of(&world);
        assert_eq!(hidden.input_region_rects.len(), 1);
        assert_eq!(
            hidden.input_region_rects[0],
            super::geometry::hit_rect_i32(&layout.hit_rect)
        );

        // ② error 档：新会话 working -> turn/end error 立即进入终态。
        inject_work_event(&world, "s2", "turn/start", 1, json!({}));
        inject_work_event(
            &world,
            "s2",
            "user/message",
            2,
            json!({"source": {"kind": "user"}}),
        );
        inject_work_event(
            &world,
            "s2",
            "tool/call",
            3,
            json!({"name": "pwsh", "arguments": ""}),
        );
        inject_work_event(
            &world,
            "s2",
            "turn/end",
            4,
            json!({"reason": {"kind": "error"}}),
        );
        let error = snapshot_of(&world);
        assert_eq!(error.work_state, Some(WorkState::Error));
        assert_eq!(error.anim, "工作状态-垂头叹气冒汗");
        assert_eq!(error.bubble_slot, BubbleSlot::WorkTerminal);
        assert!(
            error
                .bubble_text
                .as_deref()
                .is_some_and(|text| ERROR_TEXTS.contains(&text)),
            "error bubble text was {:?}",
            error.bubble_text
        );

        // ③ 睡觉忽略工作状态：动画保持睡姿循环，不弹工作气泡。
        assert!(world.request_sleep("main"));
        wait_until_for(
            "sleep advances to loop",
            Duration::from_secs(20),
            &mut || snapshot_of(&world).sleep_phase == Some(super::sleep::SleepPhase::Loop),
        );
        let sleep_anim = snapshot_of(&world).anim;
        assert_eq!(sleep_anim, "睡觉-循环");
        inject_work_event(&world, "s3", "turn/start", 1, json!({}));
        inject_work_event(
            &world,
            "s3",
            "user/message",
            2,
            json!({"source": {"kind": "user"}}),
        );
        pump(Duration::from_millis(200));
        let sleeping = snapshot_of(&world);
        assert_eq!(sleeping.sleep_phase, Some(super::sleep::SleepPhase::Loop));
        assert_eq!(sleeping.anim, "睡觉-循环");
        assert!(
            !matches!(
                sleeping.bubble_slot,
                BubbleSlot::Work | BubbleSlot::WorkTerminal
            ),
            "sleeping pet ignores work status bubbles"
        );
        world.request_wake("main");
        wait_until_for(
            "wake returns to awake state",
            Duration::from_secs(20),
            &mut || snapshot_of(&world).sleep_phase.is_none(),
        );
        pump(Duration::from_millis(200));

        // ④ 本地 say：anim=false 只弹气泡，点击戳破；duration=0 只联动动画；anim=true 播 whisper。
        let before_say = snapshot_of(&world).anim;
        let say_plain = LocalSay {
            text: "测试碎碎念".to_owned(),
            image: None,
            url: None,
            duration: Some(10_000),
            anim: Some(false),
        };
        assert!(world.say("main", &say_plain));
        let said = snapshot_of(&world);
        assert_eq!(said.whisper.as_deref(), Some("测试碎碎念"));
        assert_eq!(said.bubble_slot, BubbleSlot::Whisper);
        assert_eq!(said.bubble_text.as_deref(), Some("测试碎碎念"));
        assert_eq!(
            said.anim, before_say,
            "anim=false must not switch animation"
        );
        assert!(said.bubble_clickable, "whisper bubble can be popped");
        wait_until_for(
            "whisper bubble renders",
            Duration::from_secs(3),
            &mut || {
                let snapshot = snapshot_of(&world);
                snapshot.bubble_visible && snapshot.bubble_rect.is_some()
            },
        );
        assert!(world.click_bubble_at("main", Instant::now()));
        assert_eq!(
            snapshot_of(&world).bubble_slot,
            BubbleSlot::None,
            "clicking the whisper bubble pops it"
        );

        let only_anim = LocalSay {
            text: "只播动画".to_owned(),
            image: None,
            url: None,
            duration: Some(0),
            anim: Some(true),
        };
        assert!(world.say("main", &only_anim));
        let animation_only = snapshot_of(&world);
        assert_eq!(
            animation_only.bubble_slot,
            BubbleSlot::None,
            "duration=0 keeps the bubble hidden"
        );
        assert!(
            WHISPER_ANIMS.contains(&animation_only.anim.as_str()),
            "local say with anim=true plays a whisper animation: {}",
            animation_only.anim
        );

        let say_anim = LocalSay {
            text: "第三句".to_owned(),
            image: None,
            url: None,
            duration: None,
            anim: Some(true),
        };
        assert!(world.say("main", &say_anim));
        let whisper = snapshot_of(&world);
        assert_eq!(whisper.bubble_slot, BubbleSlot::Whisper);
        assert_eq!(whisper.bubble_text.as_deref(), Some("第三句"));
        assert!(WHISPER_ANIMS.contains(&whisper.anim.as_str()));
        assert!(world.click_bubble_at("main", Instant::now()));
        assert_eq!(snapshot_of(&world).bubble_slot, BubbleSlot::None);

        // ⑤ 四态回退：FallbackUpdate 进入 fallback 模式，Clear 后空闲并停掉循环动画回随机链。
        let meta = SessionMeta {
            session_id: "s-fb".to_owned(),
            origin: None,
            delegation_depth: None,
        };
        world.on_work_msg(&WorkStreamMsg::FallbackUpdate {
            meta: meta.clone(),
            update: FallbackUpdate::State {
                session_id: "s-fb".to_owned(),
                state: WorkState::Working,
                seq: 1,
            },
        });
        wait_until_for(
            "fallback working state reflects on pet",
            Duration::from_secs(3),
            &mut || {
                let snapshot = snapshot_of(&world);
                snapshot.work_state == Some(WorkState::Working)
                    && snapshot.anim == "工作状态-忙碌点按"
                    && snapshot.bubble_slot == BubbleSlot::Work
            },
        );
        assert!(
            world.describe().contains("work_mode=fallback"),
            "describe should report fallback mode: {}",
            world.describe()
        );
        world.on_work_msg(&WorkStreamMsg::FallbackUpdate {
            meta,
            update: FallbackUpdate::Clear {
                session_id: "s-fb".to_owned(),
            },
        });
        let cleared = snapshot_of(&world);
        assert_eq!(cleared.work_state, None);
        assert_eq!(cleared.bubble_slot, BubbleSlot::None);
        wait_until_for(
            "looping work animation stops and returns to random chain",
            Duration::from_secs(25),
            &mut || snapshot_of(&world).anim != "工作状态-忙碌点按",
        );

        drop(world);
        wait_until("work status pet layer disappears", || {
            count_layers(super::NAMESPACE) == 0
        });
        assert!(
            crate::test_ui::webkit_processes().is_empty(),
            "pet mode never starts WebKit"
        );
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
            std::env::temp_dir().join(format!("bot-glance-{name}-{}-{nanos}", std::process::id()));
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
