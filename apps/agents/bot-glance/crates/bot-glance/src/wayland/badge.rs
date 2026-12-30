//! 原生 Cairo 极简悬浮徽章（零 GTK4、按徽章尺寸分配 SHM）。
//!
//! 绘制 6 种运行态视觉（空闲 / 连接中 / 工作中 / 待输入 / 出错 / 完成）、自定义 PNG / SVG 图标、
//! 并发运行数角标与拖动光环；完整保留长按拖动、零漂移回写配置、短按打开快捷输入、
//! 中键大爆炸、右键弹出菜单（委派给按需 UI 进程）与跨后端会话状态汇总。

use super::monitors::OutputSet;
use super::surface::{LayerSurface, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};
use super::text;
use bot_glance_core::backend::{BackendId, BotEvent, BotRunState};
use bot_glance_core::i18n;
use bot_glance_dsh_adapter::dsh_client::{BridgeEvent, BridgeStatus, SessionEvent};
use bot_glance_shared::config::{self, WidgetConfig};
use bot_glance_shared::ipc::{DaemonPush, MenuItemDto, ToastKindDto};
use bot_glance_shared::pet::geometry::displays as gd;
use bot_glance_shared::work_phrases::sanitize_bot_toast_summary;
use std::collections::HashMap;
use std::f64::consts::PI;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_region, wl_shm, wl_shm_pool};
use wayland_client::{Dispatch, QueueHandle};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::ZwlrLayerShellV1;

const BADGE_NAMESPACE: &str = "bot-glance-widget";
const DRAG_MOVE_THRESHOLD: f64 = 5.0;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BadgeLook {
    #[default]
    Idle,
    Connecting,
    Working,
    NeedsInput,
    Error,
    Done,
}

impl BadgeLook {
    fn ring_rgba(self) -> (f64, f64, f64, f64) {
        match self {
            Self::Idle => (0.28, 0.56, 0.54, 0.90),
            Self::Connecting => (0.52, 0.62, 0.66, 0.85),
            Self::Working => (0.09, 0.64, 0.56, 0.98),
            Self::NeedsInput => (0.90, 0.56, 0.14, 0.98),
            Self::Error => (0.85, 0.24, 0.28, 0.98),
            Self::Done => (0.14, 0.66, 0.44, 0.98),
        }
    }

    fn fill_rgba(self) -> (f64, f64, f64, f64) {
        match self {
            Self::Idle => (0.14, 0.17, 0.19, 0.90),
            Self::Connecting => (0.16, 0.18, 0.20, 0.88),
            Self::Working => (0.09, 0.22, 0.20, 0.94),
            Self::NeedsInput => (0.26, 0.18, 0.08, 0.94),
            Self::Error => (0.26, 0.10, 0.11, 0.94),
            Self::Done => (0.10, 0.24, 0.17, 0.94),
        }
    }
}

fn aggregate_look(
    bridge: Option<BadgeLook>,
    states: impl Iterator<Item = BotRunState> + Clone,
) -> BadgeLook {
    let has = |state| states.clone().any(|s| s == state);
    if bridge == Some(BadgeLook::Error) || has(BotRunState::Error) {
        BadgeLook::Error
    } else if has(BotRunState::NeedsInput) {
        BadgeLook::NeedsInput
    } else if has(BotRunState::Working) {
        BadgeLook::Working
    } else if has(BotRunState::Done) {
        BadgeLook::Done
    } else {
        bridge.unwrap_or_default()
    }
}

/// 徽章动作输出：供守护进程主循环转发给按需 UI 或路由器。
#[derive(Debug)]
pub enum BadgeAction {
    PushUi(Box<DaemonPush>),
    OpenDshMain,
    OpenSettings,
    Reconnect,
    Quit,
}

impl BadgeAction {
    pub fn push_ui(push: DaemonPush) -> Self {
        Self::PushUi(Box::new(push))
    }
}

/// 原生 Wayland 悬浮徽章实例。
pub struct NativeBadge {
    pub surface: LayerSurface,
    config: WidgetConfig,
    icon: BadgeIcon,
    look: BadgeLook,
    sessions: HashMap<String, BotRunState>,
    bot_states: HashMap<(BackendId, String), BotRunState>,
    bridge: Option<BadgeLook>,
    origin: (i32, i32),
    press_origin: (i32, i32),
    dragging: bool,
    press_started: Option<Instant>,
    press_surface_xy: (f64, f64),
    pointer_xy: (f64, f64),
    drag_moved: bool,
    dirty: bool,
    done_clear_at: Option<Instant>,
    pulse_phase: f64,
    last_tick: Instant,
}

impl NativeBadge {
    pub fn create(
        compositor: &wl_compositor::WlCompositor,
        layer_shell: &ZwlrLayerShellV1,
        qh: &QueueHandle<super::WaylandState>,
        outputs: &OutputSet,
        config: &WidgetConfig,
    ) -> Self {
        let size = config.size.clamp(36, 96);
        let (index, (x, y)) = Self::placement(outputs, config);
        let out = outputs.outputs.get(index);
        let origin = out.map_or((0, 0), |o| (o.logical_x, o.logical_y));
        let output_key = out
            .map(|o| o.key(index))
            .unwrap_or_else(|| "default".to_owned());
        let scale = out.map(|o| o.scale.max(1)).unwrap_or(1);

        let mut surface = LayerSurface::create(
            compositor,
            layer_shell,
            qh,
            out.map(|o| &o.wl_output),
            output_key,
            &config.layer,
            BADGE_NAMESPACE,
            size,
            size,
            scale,
            "badge",
        );
        surface.set_position(x, y);
        surface.set_input_rect(compositor, qh, Some((0, 0, size, size)));

        let icon = BadgeIcon::load(&config.icon_path);
        Self {
            surface,
            config: config.clone(),
            icon,
            look: BadgeLook::Idle,
            sessions: HashMap::new(),
            bot_states: HashMap::new(),
            bridge: None,
            origin,
            press_origin: (0, 0),
            dragging: false,
            press_started: None,
            press_surface_xy: (0.0, 0.0),
            pointer_xy: (0.0, 0.0),
            drag_moved: false,
            dirty: true,
            done_clear_at: None,
            pulse_phase: 0.0,
            last_tick: Instant::now(),
        }
    }

    pub fn apply_config<D>(
        &mut self,
        compositor: &wl_compositor::WlCompositor,
        qh: &QueueHandle<D>,
        outputs: &OutputSet,
        config: &WidgetConfig,
    ) where
        D: Dispatch<wl_region::WlRegion, ()> + 'static,
    {
        let size = config.size.clamp(36, 96);
        if self.config.icon_path != config.icon_path {
            self.icon = BadgeIcon::load(&config.icon_path);
        }
        if self.config.size != size {
            self.surface.set_size(size, size);
            self.surface
                .set_input_rect(compositor, qh, Some((0, 0, size, size)));
        }
        if self.config.layer != config.layer {
            self.surface.set_layer(&config.layer);
        }
        let moved = self.config.monitor != config.monitor
            || self.config.pos_x != config.pos_x
            || self.config.pos_y != config.pos_y
            || self.config.size != size;
        self.config = config.clone();
        if moved {
            self.restore(outputs);
        }
        self.dirty = true;
    }

    fn placement(outputs: &OutputSet, config: &WidgetConfig) -> (usize, (i32, i32)) {
        let areas = outputs.areas();
        let size = config.size.clamp(36, 96);
        let Some((index, global)) = gd::badge_position(
            &areas,
            config.monitor.as_deref(),
            config.pos_x,
            config.pos_y,
            size,
            24,
        ) else {
            return (0, (0, 0));
        };
        let area = areas[index].area;
        let mut local = gd::badge_local_in_area(area, global);
        if config.pos_x < 0 || config.pos_y < 0 {
            let max_x = (area.width as i32 - size).max(0);
            let max_y = (area.height as i32 - size).max(0);
            local.0 = if config.pos_x < 0 {
                (max_x - 24).max(16)
            } else {
                config.pos_x
            }
            .min(max_x);
            local.1 = if config.pos_y < 0 {
                (max_y - 64).max(16)
            } else {
                config.pos_y
            }
            .min(max_y);
        }
        (index, local)
    }

    fn place(&mut self, outputs: &OutputSet, index: usize, local: (i32, i32)) {
        let Some(out) = outputs.outputs.get(index) else {
            return;
        };
        let size = self.config.size.clamp(36, 96);
        self.origin = (out.logical_x, out.logical_y);
        self.dirty |= self
            .surface
            .retarget(out, index, Some((0, 0, size, size)), self.dragging);
        self.surface.set_position(local.0, local.1);
    }

    fn restore(&mut self, outputs: &OutputSet) {
        let (index, local) = Self::placement(outputs, &self.config);
        self.press_started = None;
        self.dragging = false;
        self.surface.end_grab();
        self.place(outputs, index, local);
    }

    pub(super) fn relocate(&mut self, outputs: &OutputSet) {
        let key = self.surface.output_key.clone();
        let old = (self.surface.margin_left, self.surface.margin_top);
        self.config.monitor = Some(key.clone());
        self.config.pos_x = old.0;
        self.config.pos_y = old.1;
        self.restore(outputs);
        if self.surface.output_key != key
            || old != (self.surface.margin_left, self.surface.margin_top)
        {
            self.save_position();
        }
    }

    pub fn reset_position(&mut self, outputs: &OutputSet) {
        self.config.monitor = None;
        self.config.pos_x = -1;
        self.config.pos_y = -1;
        self.restore(outputs);
        if let Err(error) =
            config::config_path().and_then(|path| config::save_widget_position(path, -1, -1))
        {
            log::warn!("badge: position reset not persisted: {error}");
        }
        self.dirty = true;
    }

    fn save_position(&mut self) {
        self.config.monitor = Some(self.surface.output_key.clone());
        self.config.pos_x = self.surface.margin_left;
        self.config.pos_y = self.surface.margin_top;
        if let Ok(path) = config::config_path() {
            if let Err(error) = config::save_widget_position_on_monitor(
                &path,
                self.config.monitor.as_deref(),
                self.config.pos_x,
                self.config.pos_y,
            ) {
                log::warn!("badge: position save failed: {error}");
            }
        }
    }

    pub fn anchor_rect(&self) -> (i32, i32, i32, i32) {
        (
            self.origin.0 + self.surface.margin_left,
            self.origin.1 + self.surface.margin_top,
            self.surface.logical_w,
            self.surface.logical_h,
        )
    }

    pub fn describe(&self) -> String {
        format!(
            "badge({}x{} @ {},{} look={:?} running={})",
            self.surface.logical_w,
            self.surface.logical_h,
            self.surface.margin_left,
            self.surface.margin_top,
            self.look,
            self.running_count()
        )
    }

    pub fn running_count(&self) -> usize {
        self.sessions
            .values()
            .chain(self.bot_states.values())
            .filter(|s| matches!(s, BotRunState::Working | BotRunState::NeedsInput))
            .count()
    }

    fn recompute_look(&mut self) {
        let states = self
            .sessions
            .values()
            .chain(self.bot_states.values())
            .copied();
        if !states.clone().any(|s| s == BotRunState::Done) {
            self.done_clear_at = None;
        }
        let next = aggregate_look(self.bridge, states);
        if next != self.look {
            self.look = next;
            self.dirty = true;
        }
    }

    pub fn on_bridge_event(&mut self, event: &BridgeEvent) -> Option<BadgeAction> {
        let mut toast = None;
        match event {
            BridgeEvent::Status(status) => {
                self.bridge = Some(match status {
                    BridgeStatus::Connecting { .. } => BadgeLook::Connecting,
                    BridgeStatus::Connected => {
                        // 重连快照只补仍在运行的会话；不要误清其它后端或重复 Connected。
                        if self.bridge != Some(BadgeLook::Idle) {
                            self.sessions.clear();
                            self.bot_states.retain(|(b, _), _| *b != BackendId::Dsh);
                        }
                        BadgeLook::Idle
                    }
                    BridgeStatus::Failed(_) | BridgeStatus::NeedsSetup(_) => BadgeLook::Error,
                });
                self.recompute_look();
            }
            BridgeEvent::Session(session) => match session {
                SessionEvent::Working { session_id, .. } => {
                    self.sessions
                        .insert(session_id.clone(), BotRunState::Working);
                    self.recompute_look();
                    self.dirty = true;
                }
                SessionEvent::NeedsInput {
                    session_id,
                    title,
                    summary,
                } => {
                    self.sessions
                        .insert(session_id.clone(), BotRunState::NeedsInput);
                    self.recompute_look();
                    self.dirty = true;
                    toast = Some(BadgeAction::push_ui(DaemonPush::ShowToast {
                        anchor: self.anchor_rect(),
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
                    self.sessions.insert(session_id.clone(), BotRunState::Error);
                    self.recompute_look();
                    self.dirty = true;
                    toast = Some(BadgeAction::push_ui(DaemonPush::ShowToast {
                        anchor: self.anchor_rect(),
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
                SessionEvent::Done { session_id, title } => {
                    self.sessions.insert(session_id.clone(), BotRunState::Done);
                    self.done_clear_at = Some(
                        Instant::now() + Duration::from_secs(self.config.done_toast_secs.max(3)),
                    );
                    self.recompute_look();
                    self.dirty = true;
                    if self.config.done_toast_secs > 0 {
                        toast = Some(BadgeAction::push_ui(DaemonPush::ShowToast {
                            anchor: self.anchor_rect(),
                            title: session_display_title(title.as_deref(), session_id),
                            status: i18n::t("wt.toast.status_done"),
                            kind: ToastKindDto::Done,
                            badge: Some("DSH".to_owned()),
                            backend: Some(BackendId::Dsh),
                            bot_id: None,
                            conversation_id: Some(session_id.clone()),
                            session_id: Some(session_id.clone()),
                            duration_secs: self.config.done_toast_secs,
                        }));
                    }
                }
                SessionEvent::Removed { session_id } => {
                    self.sessions.remove(session_id);
                    self.recompute_look();
                    self.dirty = true;
                }
            },
            BridgeEvent::PromptSubmitted { .. } => {
                toast = Some(BadgeAction::push_ui(DaemonPush::PromptSubmitted));
            }
            BridgeEvent::PromptFailed { error } => {
                toast = Some(BadgeAction::push_ui(DaemonPush::PromptFailed {
                    reason: error.render(i18n::active()),
                }));
            }
            BridgeEvent::Work(_) => {}
        }
        toast
    }

    pub fn on_bot_event(
        &mut self,
        event: &BotEvent,
        bot_name: &str,
        backend_label: &str,
        conversation_id: Option<String>,
    ) -> Option<BadgeAction> {
        let BotEvent::StatusChanged {
            backend,
            bot_id,
            state,
            summary,
            ..
        } = event
        else {
            return None;
        };
        let key = (*backend, bot_id.clone());
        match state {
            BotRunState::Idle => {
                self.bot_states.remove(&key);
            }
            other => {
                self.bot_states.insert(key, *other);
            }
        }
        if *state == BotRunState::Done {
            self.done_clear_at =
                Some(Instant::now() + Duration::from_secs(self.config.done_toast_secs.max(3)));
        }
        self.recompute_look();
        self.dirty = true;

        let detail = sanitize_bot_toast_summary(summary);
        match state {
            BotRunState::NeedsInput => Some(BadgeAction::push_ui(DaemonPush::ShowToast {
                anchor: self.anchor_rect(),
                title: bot_name.to_owned(),
                status: detail.unwrap_or_else(|| i18n::t("wt.toast.status_needs_input")),
                kind: ToastKindDto::NeedsInput,
                badge: Some(backend_label.to_owned()),
                backend: Some(*backend),
                bot_id: Some(bot_id.clone()),
                conversation_id,
                session_id: None,
                duration_secs: 0,
            })),
            BotRunState::Error => Some(BadgeAction::push_ui(DaemonPush::ShowToast {
                anchor: self.anchor_rect(),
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
            BotRunState::Done if self.config.done_toast_secs > 0 => {
                Some(BadgeAction::push_ui(DaemonPush::ShowToast {
                    anchor: self.anchor_rect(),
                    title: bot_name.to_owned(),
                    status: detail.unwrap_or_else(|| i18n::t("wt.toast.status_done")),
                    kind: ToastKindDto::Done,
                    badge: Some(backend_label.to_owned()),
                    backend: Some(*backend),
                    bot_id: Some(bot_id.clone()),
                    conversation_id,
                    session_id: None,
                    duration_secs: self.config.done_toast_secs,
                }))
            }
            _ => None,
        }
    }

    pub fn on_backend_disabled(&mut self, backend: BackendId) {
        if backend == BackendId::Dsh {
            self.sessions.clear();
            self.bridge = None;
        }
        self.bot_states.retain(|(b, _), _| *b != backend);
        self.recompute_look();
        self.dirty = true;
    }

    pub fn announce_toast(&self, title: &str, status: &str) -> BadgeAction {
        BadgeAction::push_ui(DaemonPush::ShowToast {
            anchor: self.anchor_rect(),
            title: title.to_owned(),
            status: status.to_owned(),
            kind: ToastKindDto::Info,
            badge: None,
            backend: None,
            bot_id: None,
            conversation_id: None,
            session_id: None,
            duration_secs: 5,
        })
    }

    pub fn on_pointer_motion(&mut self, sx: f64, sy: f64, outputs: &OutputSet) {
        self.pointer_xy = (sx, sy);
        let Some(started) = self.press_started else {
            return;
        };
        let dx = sx - self.press_surface_xy.0;
        let dy = sy - self.press_surface_xy.1;
        let long_enough = started.elapsed() >= Duration::from_millis(self.config.long_press_ms);
        if !self.dragging && (long_enough || dx.hypot(dy) >= DRAG_MOVE_THRESHOLD * 2.5) {
            self.dragging = true;
            self.dirty = true;
        }
        if self.dragging {
            let size = self.config.size.clamp(36, 96);
            let x = f64::from(self.press_origin.0) + dx;
            let y = f64::from(self.press_origin.1) + dy;
            let half = f64::from(size) / 2.0;
            if let Some((index, out)) = outputs.nearest_or_first(x + half, y + half) {
                let global =
                    gd::clamp_badge_to_area(out.rect(), (x.round() as i32, y.round() as i32), size);
                self.place(outputs, index, gd::badge_local_in_area(out.rect(), global));
            }
            self.drag_moved = true;
        }
    }

    pub fn on_pointer_button(
        &mut self,
        button: u32,
        pressed: bool,
        dsh_main_available: bool,
    ) -> Option<BadgeAction> {
        if pressed {
            match button {
                BTN_LEFT => {
                    self.press_started = Some(Instant::now());
                    self.press_surface_xy = self.pointer_xy;
                    let (x, y, _, _) = self.anchor_rect();
                    self.press_origin = (x, y);
                    self.dragging = false;
                    self.drag_moved = false;
                }
                BTN_MIDDLE => {
                    return Some(BadgeAction::push_ui(DaemonPush::OpenBigBang {
                        pet_id: None,
                        anchor: self.anchor_rect(),
                        text: None,
                    }));
                }
                BTN_RIGHT => {
                    let items = build_badge_context_menu(dsh_main_available);
                    let anchor = (
                        self.anchor_rect().0 + self.pointer_xy.0.round() as i32,
                        self.anchor_rect().1 + self.pointer_xy.1.round() as i32,
                    );
                    return Some(BadgeAction::push_ui(DaemonPush::ShowContextMenu {
                        anchor,
                        pet_id: "__badge__".to_owned(),
                        items,
                    }));
                }
                _ => {}
            }
            return None;
        }

        if button == BTN_LEFT && self.press_started.take().is_some() {
            self.surface.end_grab();
            if self.dragging || self.drag_moved {
                self.dragging = false;
                self.drag_moved = false;
                self.dirty = true;
                self.save_position();
                return None;
            }
            return Some(BadgeAction::push_ui(DaemonPush::TogglePrompt {
                pet_id: None,
                anchor: self.anchor_rect(),
                text: None,
                paths: Vec::new(),
                force_open: false,
            }));
        }
        None
    }

    pub fn on_drop(&self, text: Option<String>, paths: Vec<PathBuf>) -> BadgeAction {
        BadgeAction::push_ui(DaemonPush::TogglePrompt {
            pet_id: None,
            anchor: self.anchor_rect(),
            text,
            paths,
            force_open: true,
        })
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.saturating_duration_since(self.last_tick).as_secs_f64();
        self.last_tick = now;
        self.dirty |= self.icon.poll();

        if let Some(deadline) = self.done_clear_at {
            if now >= deadline {
                self.done_clear_at = None;
                self.sessions.retain(|_, s| *s != BotRunState::Done);
                self.bot_states
                    .retain(|_, s| !matches!(s, BotRunState::Done));
                self.recompute_look();
            }
        }
        if let Some(started) = self.press_started {
            if !self.dragging
                && started.elapsed() >= Duration::from_millis(self.config.long_press_ms)
            {
                self.dragging = true;
                self.dirty = true;
            }
        }
        if matches!(
            self.look,
            BadgeLook::Working | BadgeLook::Connecting | BadgeLook::NeedsInput
        ) {
            self.pulse_phase = (self.pulse_phase + dt * 2.6) % (2.0 * PI);
            self.dirty = true;
        }
    }

    pub fn on_configure(&mut self, serial: u32, width: u32, height: u32) {
        self.surface.on_configure(serial, width, height);
        self.dirty = true;
    }

    /// 需要快速刷新时返回下一帧期限；锚定在上次 tick 上，避免事件循环重算期限拖慢节拍。
    pub fn next_frame_deadline(&self, frame: std::time::Duration) -> Option<Instant> {
        self.needs_fast_tick().then(|| self.last_tick + frame)
    }

    pub fn needs_fast_tick(&self) -> bool {
        self.dragging
            || self.icon.pending.is_some()
            || self.dirty
            || self.press_started.is_some()
            || self.done_clear_at.is_some()
            || matches!(
                self.look,
                BadgeLook::Working | BadgeLook::Connecting | BadgeLook::NeedsInput
            )
    }

    pub fn render_if_dirty<D>(&mut self, shm: &wl_shm::WlShm, qh: &QueueHandle<D>)
    where
        D: Dispatch<wl_shm_pool::WlShmPool, ()> + Dispatch<wl_buffer::WlBuffer, ()> + 'static,
    {
        if !self.dirty || !self.surface.configured {
            return;
        }
        let look = self.look;
        let opacity = self.config.opacity.clamp(0.2, 1.0);
        let dragging = self.dragging;
        let running = self.running_count();
        let pulse = self.pulse_phase;
        let icon = self.icon.image.as_ref();

        if let Err(error) = self.surface.present_cairo(shm, qh, |cr, w, h| {
            draw_badge(cr, w, h, look, opacity, dragging, running, pulse, icon);
        }) {
            log::debug!("badge: render skipped: {error}");
        } else {
            self.dirty = false;
        }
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

fn build_badge_context_menu(dsh_main_available: bool) -> Vec<MenuItemDto> {
    let mut items = Vec::new();
    if dsh_main_available {
        items.push(MenuItemDto {
            label: i18n::t("wt.tray.menu_open_main"),
            action: Some("badge:open_main".to_owned()),
            checked: false,
            separator: false,
            children: Vec::new(),
        });
    }
    items.push(MenuItemDto {
        label: i18n::t("wt.tray.menu_quick_prompt"),
        action: Some("badge:toggle_prompt".to_owned()),
        checked: false,
        separator: false,
        children: Vec::new(),
    });
    for (label, action) in [
        (i18n::t("wt.prompt.big_bang"), "badge:big_bang"),
        (i18n::t("wt.widget.menu_reset"), "badge:reset"),
    ] {
        items.push(MenuItemDto {
            label,
            action: Some(action.to_owned()),
            checked: false,
            separator: false,
            children: Vec::new(),
        });
    }
    items.push(MenuItemDto {
        label: i18n::t("wt.tray.menu_settings"),
        action: Some("badge:open_settings".to_owned()),
        checked: false,
        separator: false,
        children: Vec::new(),
    });
    items.push(MenuItemDto {
        label: i18n::t("wt.tray.menu_reconnect"),
        action: Some("badge:reconnect".to_owned()),
        checked: false,
        separator: false,
        children: Vec::new(),
    });
    items.push(MenuItemDto {
        label: String::new(),
        action: None,
        checked: false,
        separator: true,
        children: Vec::new(),
    });
    items.push(MenuItemDto {
        label: i18n::t("wt.tray.menu_quit"),
        action: Some("badge:quit".to_owned()),
        checked: false,
        separator: false,
        children: Vec::new(),
    });
    items
}

#[allow(
    clippy::too_many_arguments,
    reason = "Cairo badge draw helper takes explicit immutable render parameters"
)]
fn draw_badge(
    cr: &cairo::Context,
    w: f64,
    h: f64,
    look: BadgeLook,
    opacity: f64,
    dragging: bool,
    running: usize,
    pulse_phase: f64,
    icon: Option<&cairo::ImageSurface>,
) {
    let cx = w * 0.5;
    let cy = h * 0.5;
    let r = (w.min(h) * 0.5 - 3.0).max(8.0);
    let (fr, fg, fb, fa) = look.fill_rgba();
    let (rr, rg, rb, ra) = look.ring_rgba();

    cr.arc(cx, cy, r, 0.0, 2.0 * PI);
    cr.set_source_rgba(fr, fg, fb, fa * opacity);
    let _ = cr.fill();

    if let Some(img) = icon {
        let iw = f64::from(img.width().max(1));
        let ih = f64::from(img.height().max(1));
        let target = r * 1.42;
        let scale = (target / iw).min(target / ih);
        let _ = cr.save();
        cr.arc(cx, cy, r - 2.0, 0.0, 2.0 * PI);
        cr.clip();
        cr.translate(cx - iw * scale * 0.5, cy - ih * scale * 0.5);
        cr.scale(scale, scale);
        let _ = cr.set_source_surface(img, 0.0, 0.0);
        let _ = cr.paint_with_alpha(opacity);
        let _ = cr.restore();
    } else {
        let dot_r = (r * 0.30).clamp(4.0, 10.0);
        let pulse_scale = if matches!(look, BadgeLook::Working | BadgeLook::NeedsInput) {
            1.0 + 0.14 * pulse_phase.sin()
        } else {
            1.0
        };
        cr.arc(cx, cy, dot_r * pulse_scale, 0.0, 2.0 * PI);
        cr.set_source_rgba(rr, rg, rb, ra * opacity);
        let _ = cr.fill();
    }

    cr.arc(cx, cy, r - 1.0, 0.0, 2.0 * PI);
    if dragging {
        cr.set_source_rgba(0.96, 0.98, 1.0, 0.95);
        cr.set_line_width(2.5);
    } else {
        let ring_alpha = if matches!(look, BadgeLook::Working | BadgeLook::Connecting) {
            (0.62 + 0.34 * (0.5 + 0.5 * pulse_phase.sin())) * opacity
        } else {
            ra * opacity
        };
        cr.set_source_rgba(rr, rg, rb, ring_alpha);
        cr.set_line_width(2.0);
    }
    let _ = cr.stroke();

    if running > 1 {
        let label = running.min(99).to_string();
        let br = 8.5;
        let bx = w - br - 1.5;
        let by = h - br - 1.5;
        cr.arc(bx, by, br, 0.0, 2.0 * PI);
        cr.set_source_rgba(0.08, 0.54, 0.48, 0.96);
        let _ = cr.fill();
        cr.arc(bx, by, br, 0.0, 2.0 * PI);
        cr.set_source_rgba(0.95, 0.98, 0.98, 0.85);
        cr.set_line_width(1.0);
        let _ = cr.stroke();

        let layout = text::create_layout(cr);
        let mut desc = pango::FontDescription::from_string("Sans Bold 9");
        desc.set_absolute_size(10.0 * f64::from(pango::SCALE));
        layout.set_font_description(Some(&desc));
        layout.set_text(&label);
        let (tw, th) = layout.pixel_size();
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.98);
        cr.move_to(bx - f64::from(tw) * 0.5, by - f64::from(th) * 0.5);
        text::show_layout(cr, &layout);
    }
}

#[derive(Default)]
struct BadgeIcon {
    image: Option<cairo::ImageSurface>,
    pending: Option<std::sync::mpsc::Receiver<Option<Vec<u8>>>>,
}

impl BadgeIcon {
    fn load(path: &str) -> Self {
        let path = std::path::Path::new(path.trim());
        if path.as_os_str().is_empty() {
            return Self::default();
        }
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
        {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let path = path.to_owned();
            match std::thread::Builder::new()
                .name("badge-icon".into())
                .spawn(move || {
                    let result = rasterize_svg(&path);
                    // 配置切换后旧的接收端已经消失，不得覆盖新图标。
                    let _ = tx.send(result);
                }) {
                Ok(_) => {
                    return Self {
                        image: None,
                        pending: Some(rx),
                    }
                }
                Err(err) => log::warn!("badge: cannot start SVG loader: {err}"),
            }
            return Self::default();
        }
        let image = std::fs::File::open(path)
            .ok()
            .and_then(|mut file| cairo::ImageSurface::create_from_png(&mut file).ok());
        if image.is_none() {
            log::warn!("badge: cannot load PNG icon; using default");
        }
        Self {
            image,
            pending: None,
        }
    }

    fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        let bytes = match rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(_) => None,
            Ok(bytes) => bytes,
        };
        self.pending = None;
        self.image =
            bytes.and_then(|data| cairo::ImageSurface::create_from_png(&mut data.as_slice()).ok());
        if self.image.is_none() {
            log::warn!("badge: cannot load SVG icon; using default");
        }
        true
    }
}

/// 守护进程不链接 GTK；仅当配置 SVG 时启动一次有时限的无窗解码。
fn rasterize_svg(path: &std::path::Path) -> Option<Vec<u8>> {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            context.block_on(async {
                let ui = crate::control_server::resolve_ui_binary();
                let child = gio::Subprocess::newv(
                    &[
                        ui.as_os_str(),
                        std::ffi::OsStr::new("--rasterize-icon"),
                        path.as_os_str(),
                    ],
                    gio::SubprocessFlags::STDOUT_PIPE,
                )
                .ok()?;
                match glib::future_with_timeout(
                    Duration::from_secs(5),
                    child.communicate_future(None),
                )
                .await
                {
                    Ok(Ok((Some(data), _))) if child.is_successful() => Some(data.to_vec()),
                    Err(_) => {
                        child.force_exit();
                        None
                    }
                    _ => None,
                }
            })
        })
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_precedes_input_work_done_and_connection_state() {
        use BotRunState::{Done, Error, NeedsInput, Working};
        let states = [Error, NeedsInput, Working, Done];
        for (start, expected) in [
            BadgeLook::Error,
            BadgeLook::NeedsInput,
            BadgeLook::Working,
            BadgeLook::Done,
            BadgeLook::Connecting,
        ]
        .into_iter()
        .enumerate()
        {
            let active = states[start..].iter().copied();
            assert_eq!(
                aggregate_look(Some(BadgeLook::Connecting), active.clone().rev()),
                expected
            );
            assert_eq!(
                aggregate_look(Some(BadgeLook::Error), active),
                BadgeLook::Error
            );
        }
        assert_eq!(aggregate_look(None, std::iter::empty()), BadgeLook::Idle);
    }

    #[test]
    fn badge_menu_keeps_actions_without_dsh() {
        let items = build_badge_context_menu(false);
        let actions: Vec<_> = items
            .iter()
            .filter_map(|item| item.action.as_deref())
            .collect();
        assert!(!actions.contains(&"badge:open_main"));
        assert!(actions.contains(&"badge:big_bang"));
        assert!(actions.contains(&"badge:reset"));
    }
}
