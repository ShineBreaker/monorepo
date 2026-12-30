//! 原生 Wayland 客户端运行时：单线程 Tokio `AsyncFd` 集成、`wl_compositor` / `wl_shm` /
//! `zwlr_layer_shell_v1` / `zxdg_output_manager_v1` / `wl_seat` / `wl_pointer` / `wl_data_device`。
//!
//! 零 GTK4、零 GDK、零 Mesa/GL/Vulkan：常驻桌面伴侣（桌宠或极简徽章）直接在此模块渲染。

pub mod badge;
pub mod monitors;
pub mod pet_surface;
pub mod shm;
pub mod surface;
pub mod text;

#[cfg(test)]
mod headless_tests;

use self::badge::{BadgeAction, NativeBadge};
use self::monitors::{OutputInfo, OutputSet};
use self::pet_surface::{NativePetWorld, PetAnimOutcome, PetWorldAction};
use self::surface::LayerSurfaceEvent;
use crate::driver::host::{DriverEffect, DriverFacts, EffectOutcome};
use crate::driver::protocol::{ErrorCode, ProtocolError};
use bot_glance_core::backend::{BackendId, BotEvent};
use bot_glance_dsh_adapter::dsh_client::BridgeEvent;
use bot_glance_shared::config::{CompanionMode, Config};
use bot_glance_shared::ipc::{AnchorRect, DaemonPush, PopupAnchor};
use bot_glance_shared::pet::quota::Reading as QuotaReading;
use bot_glance_shared::work_phrases::{
    compact_bubble_text, pet_reaction_behavior, PetReactionBehavior,
};
use std::io::Read;
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use tokio::io::unix::AsyncFd;
use tokio::sync::mpsc;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer, wl_output,
    wl_pointer, wl_region, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::xdg::xdg_output::zv1::client::{
    zxdg_output_manager_v1::ZxdgOutputManagerV1,
    zxdg_output_v1::{self, ZxdgOutputV1},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::ZwlrLayerShellV1,
    zwlr_layer_surface_v1::{self, ZwlrLayerSurfaceV1},
};

/// 桌宠/徽章向守护进程主循环发出的统一动作。
#[derive(Debug)]
pub enum CompanionAction {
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

impl CompanionAction {
    pub fn push_ui(push: DaemonPush) -> Self {
        Self::PushUi(Box::new(push))
    }
}

impl From<BadgeAction> for CompanionAction {
    fn from(a: BadgeAction) -> Self {
        match a {
            BadgeAction::PushUi(p) => Self::PushUi(p),
            BadgeAction::OpenDshMain => Self::OpenDshMain,
            BadgeAction::OpenSettings => Self::OpenSettings,
            BadgeAction::Reconnect => Self::Reconnect,
            BadgeAction::Quit => Self::Quit,
        }
    }
}

impl From<PetWorldAction> for CompanionAction {
    fn from(a: PetWorldAction) -> Self {
        match a {
            PetWorldAction::PushUi(p) => Self::PushUi(p),
            PetWorldAction::OpenDshMain => Self::OpenDshMain,
            PetWorldAction::OpenBackendWindow {
                backend,
                bot_id,
                conversation_id,
            } => Self::OpenBackendWindow {
                backend,
                bot_id,
                conversation_id,
            },
            PetWorldAction::OpenSettings => Self::OpenSettings,
            PetWorldAction::NewChat => Self::NewChat,
            PetWorldAction::Reconnect => Self::Reconnect,
            PetWorldAction::ReloadConfig => Self::ReloadConfig,
            PetWorldAction::Quit => Self::Quit,
        }
    }
}

pub enum NativeCompanion {
    Pet(Box<NativePetWorld>),
    Badge(Box<NativeBadge>),
}

struct PendingOffer {
    offer: wl_data_offer::WlDataOffer,
    mimes: Vec<String>,
}

/// `wayland-client` 事件分派状态。
pub struct WaylandState {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    layer_shell: Option<ZwlrLayerShellV1>,
    xdg_output_mgr: Option<ZxdgOutputManagerV1>,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    data_mgr: Option<wl_data_device_manager::WlDataDeviceManager>,
    data_device: Option<wl_data_device::WlDataDevice>,
    outputs: OutputSet,
    outputs_dirty: bool,
    companion: Option<NativeCompanion>,
    focused_surface: Option<wl_surface::WlSurface>,
    dsh_main_available: bool,
    ds_bot_bound: bool,
    actions_tx: mpsc::UnboundedSender<CompanionAction>,
    pending_offers: Vec<PendingOffer>,
    active_dnd_offer: Option<wl_data_offer::WlDataOffer>,
    active_dnd_mime: Option<String>,
    drop_tx: mpsc::UnboundedSender<(Option<String>, Vec<PathBuf>)>,
}

impl WaylandState {
    // 合并同一批输出移除、重排和 layer Closed，避免在过期输出上重复建层。
    fn sync_outputs(&mut self) {
        if !std::mem::take(&mut self.outputs_dirty) {
            return;
        }
        match &mut self.companion {
            Some(NativeCompanion::Badge(b)) => b.relocate(&self.outputs),
            Some(NativeCompanion::Pet(world)) => {
                for inst in &mut world.instances {
                    inst.relocate(&self.outputs);
                }
            }
            None => {}
        }
    }

    fn cancel_dnd(&mut self) {
        self.active_dnd_mime = None;
        if let Some(offer) = self.active_dnd_offer.take() {
            offer.destroy();
        }
    }

    fn new(
        actions_tx: mpsc::UnboundedSender<CompanionAction>,
        drop_tx: mpsc::UnboundedSender<(Option<String>, Vec<PathBuf>)>,
    ) -> Self {
        Self {
            compositor: None,
            shm: None,
            layer_shell: None,
            xdg_output_mgr: None,
            seat: None,
            pointer: None,
            data_mgr: None,
            data_device: None,
            outputs: OutputSet::default(),
            outputs_dirty: false,
            companion: None,
            focused_surface: None,
            dsh_main_available: false,
            ds_bot_bound: false,
            actions_tx,
            pending_offers: Vec::new(),
            active_dnd_offer: None,
            active_dnd_mime: None,
            drop_tx,
        }
    }
}

/// 供守护进程主循环持有的原生 Wayland 运行时。
pub struct WaylandRuntime {
    conn: Connection,
    queue: EventQueue<WaylandState>,
    state: WaylandState,
    async_fd: AsyncFd<OwnedFd>,
    drop_rx: mpsc::UnboundedReceiver<(Option<String>, Vec<PathBuf>)>,
}

impl WaylandRuntime {
    /// 连接 Wayland 合成器；无 `WAYLAND_DISPLAY` 或合成器不支持 `zwlr_layer_shell_v1` 时返回 `None`。
    pub fn try_connect(
        config: &Config,
        actions_tx: mpsc::UnboundedSender<CompanionAction>,
    ) -> Option<Self> {
        let conn = match Connection::connect_to_env() {
            Ok(c) => c,
            Err(error) => {
                log::info!("wayland: compositor unavailable ({error}); running headless daemon");
                return None;
            }
        };
        let (globals, mut queue) = match registry_queue_init::<WaylandState>(&conn) {
            Ok(pair) => pair,
            Err(error) => {
                log::warn!("wayland: registry init failed: {error}");
                return None;
            }
        };
        let qh = queue.handle();
        let (drop_tx, drop_rx) = mpsc::unbounded_channel();
        let mut state = WaylandState::new(actions_tx, drop_tx);

        state.compositor = globals.bind(&qh, 1..=6, ()).ok();
        state.shm = globals.bind(&qh, 1..=1, ()).ok();
        state.layer_shell = globals.bind(&qh, 1..=4, ()).ok();
        state.xdg_output_mgr = globals.bind(&qh, 1..=3, ()).ok();
        state.seat = globals.bind(&qh, 1..=7, ()).ok();
        state.data_mgr = globals.bind(&qh, 1..=3, ()).ok();

        if state.compositor.is_none() || state.shm.is_none() || state.layer_shell.is_none() {
            log::warn!("wayland: compositor missing wl_compositor/wl_shm/zwlr_layer_shell_v1");
            return None;
        }

        // 绑定全部当前在线的 `wl_output` 并挂上 `zxdg_output_v1`。
        globals.contents().with_list(|list| {
            for g in list {
                if g.interface == "wl_output" {
                    let wl_out: wl_output::WlOutput =
                        globals
                            .registry()
                            .bind(g.name, g.version.min(4), &qh, g.name);
                    let mut info = OutputInfo::new(g.name, wl_out.clone());
                    if let Some(mgr) = &state.xdg_output_mgr {
                        info.xdg_output = Some(mgr.get_xdg_output(&wl_out, &qh, g.name));
                    }
                    state.outputs.outputs.push(info);
                }
            }
        });
        if let (Some(mgr), Some(seat)) = (&state.data_mgr, &state.seat) {
            state.data_device = Some(mgr.get_data_device(seat, &qh, ()));
        }

        // 两轮往返取齐显示器逻辑几何、缩放及指针能力。
        let _ = queue.roundtrip(&mut state);
        let _ = queue.roundtrip(&mut state);

        let dup_fd = conn.as_fd().try_clone_to_owned().ok()?;
        #[allow(
            deprecated,
            reason = "OwnedFd dup'd from wayland Connection satisfies I/O safety for AsyncFd readiness"
        )]
        let async_fd = AsyncFd::new(dup_fd).ok()?;

        let mut rt = Self {
            conn,
            queue,
            state,
            async_fd,
            drop_rx,
        };
        rt.state.outputs_dirty = false;
        rt.rebuild_companion(config);
        let _ = rt.queue.roundtrip(&mut rt.state);
        rt.render_dirty();
        let _ = rt.conn.flush();
        Some(rt)
    }

    pub fn set_menu_flags(&mut self, dsh_main_available: bool, ds_bot_bound: bool) {
        self.state.dsh_main_available = dsh_main_available;
        self.state.ds_bot_bound = ds_bot_bound;
    }

    pub fn rebuild_companion(&mut self, config: &Config) {
        self.state.companion = None;
        let (Some(comp), Some(ls)) = (&self.state.compositor, &self.state.layer_shell) else {
            return;
        };
        let qh = self.queue.handle();
        match config.pet.resolved_mode() {
            CompanionMode::Hidden => {
                log::info!("companion: hidden by configuration");
            }
            CompanionMode::Badge => {
                let b = NativeBadge::create(comp, ls, &qh, &self.state.outputs, &config.widget);
                log::info!("companion: native Wayland badge active");
                self.state.companion = Some(NativeCompanion::Badge(Box::new(b)));
            }
            CompanionMode::Pet => {
                if let Some(world) =
                    NativePetWorld::try_start(comp, ls, &qh, &self.state.outputs, config)
                {
                    log::info!("companion: native Wayland pet active: {}", world.describe());
                    self.state.companion = Some(NativeCompanion::Pet(Box::new(world)));
                } else {
                    let b = NativeBadge::create(comp, ls, &qh, &self.state.outputs, &config.widget);
                    log::info!("companion: no usable pet assets; fallback to native Wayland badge");
                    self.state.companion = Some(NativeCompanion::Badge(Box::new(b)));
                }
            }
        }
        let _ = self.conn.flush();
    }

    pub fn promote_pet_if_available(&mut self, config: &Config) -> bool {
        if matches!(self.state.companion, Some(NativeCompanion::Pet(_))) {
            return true;
        }
        if config.pet.resolved_mode() != CompanionMode::Pet {
            return false;
        }
        let (Some(comp), Some(ls)) = (&self.state.compositor, &self.state.layer_shell) else {
            return false;
        };
        let qh = self.queue.handle();
        let Some(world) = NativePetWorld::try_start(comp, ls, &qh, &self.state.outputs, config)
        else {
            return false;
        };
        self.state.companion = Some(NativeCompanion::Pet(Box::new(world)));
        let _ = self.conn.flush();
        true
    }

    pub fn apply_config(&mut self, config: &Config, old: &Config) {
        let mode_changed = old.pet.resolved_mode() != config.pet.resolved_mode()
            || old.pet.selected != config.pet.selected
            || old.pet.layer != config.pet.layer
            || old.pet.assets_dir != config.pet.assets_dir;
        if mode_changed {
            self.rebuild_companion(config);
            return;
        }
        let qh = self.queue.handle();
        match &mut self.state.companion {
            Some(NativeCompanion::Pet(world)) => {
                world.apply_config(config);
                world.check_positions(config, old, &self.state.outputs);
            }
            Some(NativeCompanion::Badge(badge)) => {
                if let Some(comp) = &self.state.compositor {
                    badge.apply_config(comp, &qh, &self.state.outputs, &config.widget);
                }
            }
            None => {}
        }
        let _ = self.conn.flush();
    }

    /// 托盘不依赖任何特定实例的菜单或点击区域，也不会改变用户主动隐藏的模式。
    pub fn reset_companion_position(&mut self) {
        match &mut self.state.companion {
            Some(NativeCompanion::Pet(world)) => {
                for inst in &mut world.instances {
                    inst.return_home(&self.state.outputs);
                }
            }
            Some(NativeCompanion::Badge(_)) => self.reset_badge_position(),
            None => return,
        }
        self.render_dirty();
    }

    pub fn reset_badge_position(&mut self) {
        if let Some(NativeCompanion::Badge(badge)) = &mut self.state.companion {
            badge.reset_position(&self.state.outputs);
            let _ = self.conn.flush();
        }
    }

    pub async fn wait_readable(&self) {
        if let Ok(mut guard) = self.async_fd.readable().await {
            guard.clear_ready();
        }
    }

    /// 非阻塞派发 Wayland 事件并处理完成的拖拽投放；返回 `false` 表示合成器连接已断开。
    pub fn dispatch_events(&mut self) -> bool {
        if let Err(err) = self.queue.dispatch_pending(&mut self.state) {
            log::error!("wayland: dispatch_pending failed: {err}");
            return false;
        }
        if let Err(err) = self.conn.flush() {
            if !is_would_block(&err) {
                log::error!("wayland: flush failed: {err}");
                return false;
            }
        }
        if let Some(guard) = self.queue.prepare_read() {
            if let Err(err) = guard.read() {
                if !is_would_block(&err) {
                    log::error!("wayland: read failed: {err}");
                    return false;
                }
            }
        }
        if let Err(err) = self.queue.dispatch_pending(&mut self.state) {
            log::error!("wayland: post-read dispatch failed: {err}");
            return false;
        }
        if let Some(err) = self.conn.protocol_error() {
            log::error!("wayland: protocol error: {err}");
            return false;
        }

        self.state.sync_outputs();
        while let Ok((text, paths)) = self.drop_rx.try_recv() {
            if text.is_some() || !paths.is_empty() {
                let action = match &self.state.companion {
                    Some(NativeCompanion::Pet(w)) => {
                        Some(CompanionAction::from(w.on_drop(text, paths)))
                    }
                    Some(NativeCompanion::Badge(b)) => {
                        Some(CompanionAction::from(b.on_drop(text, paths)))
                    }
                    None => None,
                };
                if let Some(act) = action {
                    let _ = self.state.actions_tx.send(act);
                }
            }
        }
        true
    }

    /// 只在播放器、状态期限或物理动画确实需要推进时唤醒事件循环。
    pub fn next_tick_deadline(&self) -> Option<std::time::Instant> {
        let now = std::time::Instant::now();
        let frame = self.state.outputs.frame_interval();
        match &self.state.companion {
            Some(NativeCompanion::Pet(world)) => world.next_tick_deadline(now, frame),
            Some(NativeCompanion::Badge(badge)) => badge.next_frame_deadline(frame),
            _ => None,
        }
    }

    /// 每 16ms 驱动一次动画、物理、走位、气泡计时与额度轮询并提交脏帧。
    pub fn tick_and_render(&mut self) {
        match &mut self.state.companion {
            Some(NativeCompanion::Pet(world)) => world.tick(&self.state.outputs),
            Some(NativeCompanion::Badge(badge)) => badge.tick(),
            None => {}
        }
        self.render_dirty();
        let _ = self.conn.flush();
    }

    pub fn render_dirty(&mut self) {
        self.state.sync_outputs();
        if self.state.outputs.outputs.is_empty() {
            return;
        }
        let (Some(comp), Some(shm)) = (&self.state.compositor, &self.state.shm) else {
            return;
        };
        let qh = self.queue.handle();
        match &mut self.state.companion {
            Some(NativeCompanion::Pet(world)) => world.render_dirty(comp, shm, &qh),
            Some(NativeCompanion::Badge(badge)) => badge.render_if_dirty(shm, &qh),
            None => {}
        }
        let _ = self.conn.flush();
    }

    /// 仅在有前端连接时采样。解码动画不等于移动，原地播放无需分配或发送新快照。
    pub fn sync_popup_anchors(&self, anchors: &mut Vec<PopupAnchor>) -> bool {
        let mut changed = false;
        let mut count = 0;
        let mut visit = |id: &str, output: &str, body: AnchorRect, toast: AnchorRect| {
            let area = self
                .state
                .outputs
                .outputs
                .iter()
                .enumerate()
                .find(|(i, o)| {
                    if o.connector.is_empty() {
                        o.key(*i) == output
                    } else {
                        o.connector == output
                    }
                })
                .map(|(_, o)| {
                    (
                        o.logical_x,
                        o.logical_y,
                        o.effective_width(),
                        o.effective_height(),
                    )
                })
                .unwrap_or_default();
            if count == anchors.len() {
                anchors.push(PopupAnchor::default());
            }
            let old = &mut anchors[count];
            if old.id != id
                || old.output != output
                || old.area != area
                || old.body != body
                || old.toast != toast
            {
                id.clone_into(&mut old.id);
                output.clone_into(&mut old.output);
                old.area = area;
                old.body = body;
                old.toast = toast;
                changed = true;
            }
            count += 1;
        };
        match &self.state.companion {
            Some(NativeCompanion::Pet(world)) => {
                for pet in &world.instances {
                    visit(
                        &pet.id,
                        &pet.body_surface.output_key,
                        pet.body_anchor_rect(),
                        pet.toast_anchor_rect(),
                    );
                }
            }
            Some(NativeCompanion::Badge(b)) => visit(
                "__badge__",
                &b.surface.output_key,
                b.anchor_rect(),
                b.anchor_rect(),
            ),
            None => {}
        }
        if count != anchors.len() {
            anchors.truncate(count);
            changed = true;
        }
        changed
    }

    pub fn anchor_rect(&self) -> (i32, i32, i32, i32) {
        match &self.state.companion {
            Some(NativeCompanion::Pet(w)) => w.primary_anchor_rect(),
            Some(NativeCompanion::Badge(b)) => b.anchor_rect(),
            None => {
                let (w, h) = self.state.outputs.primary_size();
                ((w - 80).max(40), (h - 100).max(40), 52, 52)
            }
        }
    }

    pub fn describe(&self) -> String {
        match &self.state.companion {
            Some(NativeCompanion::Pet(w)) => format!("companion: pet; {}", w.describe()),
            Some(NativeCompanion::Badge(b)) => format!("companion: badge; {}", b.describe()),
            None => "companion: hidden".to_owned(),
        }
    }

    pub fn companion_mode_str(&self) -> &'static str {
        match &self.state.companion {
            Some(NativeCompanion::Pet(_)) => "pet",
            Some(NativeCompanion::Badge(_)) => "badge",
            None => "hidden",
        }
    }

    pub fn quota_readings(&self) -> Vec<QuotaReading> {
        match &self.state.companion {
            Some(NativeCompanion::Pet(w)) => w.quota_readings().to_vec(),
            _ => Vec::new(),
        }
    }

    pub fn announce(&mut self, text: &str) {
        match &mut self.state.companion {
            Some(NativeCompanion::Pet(w)) => w.announce(text),
            Some(NativeCompanion::Badge(b)) => {
                let act = b.announce_toast("BOT Glance", text);
                let _ = self.state.actions_tx.send(CompanionAction::from(act));
            }
            None => {}
        }
    }

    pub fn on_bridge_event(&mut self, event: &BridgeEvent) {
        let act = match &mut self.state.companion {
            Some(NativeCompanion::Pet(w)) => w.on_bridge_event(event).map(CompanionAction::from),
            Some(NativeCompanion::Badge(b)) => b.on_bridge_event(event).map(CompanionAction::from),
            None => None,
        };
        if let Some(a) = act {
            let _ = self.state.actions_tx.send(a);
        }
    }

    pub fn on_bot_event(
        &mut self,
        event: &BotEvent,
        bot_name: &str,
        backend_label: &str,
        conversation_id: Option<String>,
    ) {
        let act = match &mut self.state.companion {
            Some(NativeCompanion::Pet(w)) => w
                .on_bot_event(event, bot_name, backend_label, conversation_id)
                .map(CompanionAction::from),
            Some(NativeCompanion::Badge(b)) => b
                .on_bot_event(event, bot_name, backend_label, conversation_id)
                .map(CompanionAction::from),
            None => None,
        };
        if let Some(a) = act {
            let _ = self.state.actions_tx.send(a);
        }
    }

    pub fn on_backend_disabled(&mut self, backend: BackendId) {
        match &mut self.state.companion {
            Some(NativeCompanion::Pet(w)) => w.on_backend_disabled(backend),
            Some(NativeCompanion::Badge(b)) => b.on_backend_disabled(backend),
            None => {}
        }
    }

    pub fn handle_menu_action(&mut self, pet_id: &str, action: &str) {
        if pet_id == "__badge__" {
            let act = match action {
                "badge:open_main" => Some(CompanionAction::OpenDshMain),
                "badge:toggle_prompt" => Some(CompanionAction::push_ui(DaemonPush::TogglePrompt {
                    pet_id: None,
                    anchor: self.anchor_rect(),
                    text: None,
                    paths: Vec::new(),
                    force_open: false,
                })),
                "badge:big_bang" => Some(CompanionAction::push_ui(DaemonPush::OpenBigBang {
                    pet_id: None,
                    anchor: self.anchor_rect(),
                    text: None,
                })),
                "badge:reset" => {
                    self.reset_badge_position();
                    None
                }
                "badge:open_settings" => Some(CompanionAction::OpenSettings),
                "badge:reconnect" => Some(CompanionAction::Reconnect),
                "badge:quit" => Some(CompanionAction::Quit),
                _ => None,
            };
            if let Some(a) = act {
                let _ = self.state.actions_tx.send(a);
            }
            return;
        }
        if let Some(NativeCompanion::Pet(w)) = &mut self.state.companion {
            if let Some(act) = w.handle_menu_action(pet_id, action, &self.state.outputs) {
                let _ = self.state.actions_tx.send(CompanionAction::from(act));
            }
        }
    }

    pub fn pick_meme(&mut self, pet_id: &str, name: &str) {
        if let Some(NativeCompanion::Pet(w)) = &mut self.state.companion {
            w.pick_meme(pet_id, name);
        }
    }

    pub fn driver_facts(&self) -> DriverFacts {
        match &self.state.companion {
            Some(NativeCompanion::Pet(w)) => DriverFacts {
                companion: "pet".to_owned(),
                pets: w.driver_facts(),
                work_state: w.current_work_state().map(str::to_owned),
            },
            Some(NativeCompanion::Badge(_)) => DriverFacts {
                companion: "badge".to_owned(),
                pets: Vec::new(),
                work_state: None,
            },
            None => DriverFacts {
                companion: "none".to_owned(),
                pets: Vec::new(),
                work_state: None,
            },
        }
    }

    pub fn apply_driver_effect(
        &mut self,
        effect: &DriverEffect,
    ) -> Result<EffectOutcome, ProtocolError> {
        let no_pet = || ProtocolError::new(ErrorCode::NoPet, "no desktop companion is running");
        match &mut self.state.companion {
            Some(NativeCompanion::Pet(world)) => {
                let pet = world.first_pet_id().ok_or_else(no_pet)?;
                let outcome = |id: &str| EffectOutcome::pet(id.to_owned());
                match effect {
                    DriverEffect::Say {
                        text,
                        image,
                        duration_ms,
                        anim,
                    } => {
                        if !world.say(
                            &pet,
                            compact_bubble_text(text, 72),
                            image.clone(),
                            *duration_ms,
                            *anim,
                        ) {
                            return Err(no_pet());
                        }
                        Ok(EffectOutcome {
                            image: image.clone(),
                            ..outcome(&pet)
                        })
                    }
                    DriverEffect::Notify { title, text, .. } => {
                        let _ = self.state.actions_tx.send(CompanionAction::push_ui(
                            DaemonPush::ShowToast {
                                anchor: world.primary_anchor_rect(),
                                title: title.clone(),
                                status: text.clone(),
                                kind: bot_glance_shared::ipc::ToastKindDto::Info,
                                badge: None,
                                backend: None,
                                bot_id: None,
                                conversation_id: None,
                                session_id: None,
                                duration_secs: 5,
                            },
                        ));
                        Ok(EffectOutcome::default())
                    }
                    DriverEffect::Express { reaction } => match pet_reaction_behavior(reaction) {
                        PetReactionBehavior::Sleep => {
                            if world.request_sleep(&pet) {
                                Ok(EffectOutcome {
                                    sleeping: Some(true),
                                    ..outcome(&pet)
                                })
                            } else {
                                Err(ProtocolError::new(
                                    ErrorCode::NoSleepAnimations,
                                    "this pet has no usable sleep animation set",
                                ))
                            }
                        }
                        PetReactionBehavior::PlayOnce(r) => {
                            let anim = world.reaction_clip(&pet, &r).ok_or_else(|| {
                                ProtocolError::new(
                                    ErrorCode::UnknownAnimation,
                                    format!("animation {r:?} not found"),
                                )
                            })?;
                            match world.play_anim(&pet, &anim, true) {
                                PetAnimOutcome::Played => Ok(EffectOutcome {
                                    animation: Some(anim),
                                    ..outcome(&pet)
                                }),
                                PetAnimOutcome::UnknownPet => Err(no_pet()),
                                PetAnimOutcome::UnknownAnimation => Err(ProtocolError::new(
                                    ErrorCode::UnknownAnimation,
                                    format!("animation {anim:?} not found"),
                                )),
                            }
                        }
                    },
                    DriverEffect::PlayAnim { name, once } => {
                        match world.play_anim(&pet, name, *once) {
                            PetAnimOutcome::Played => Ok(EffectOutcome {
                                animation: Some(name.clone()),
                                ..outcome(&pet)
                            }),
                            PetAnimOutcome::UnknownPet => Err(no_pet()),
                            PetAnimOutcome::UnknownAnimation => Err(ProtocolError::new(
                                ErrorCode::UnknownAnimation,
                                format!("animation {name:?} not found"),
                            )),
                        }
                    }
                    DriverEffect::Sleep => {
                        if world.request_sleep(&pet) {
                            Ok(EffectOutcome {
                                sleeping: Some(true),
                                ..outcome(&pet)
                            })
                        } else {
                            Err(ProtocolError::new(
                                ErrorCode::NoSleepAnimations,
                                "this pet has no usable sleep animation set",
                            ))
                        }
                    }
                    DriverEffect::Wake => {
                        world.request_wake(&pet);
                        Ok(EffectOutcome {
                            sleeping: Some(false),
                            ..outcome(&pet)
                        })
                    }
                    DriverEffect::SetPosition { x, y } => {
                        let pos = world
                            .place_pet_at(&pet, *x, *y, &self.state.outputs)
                            .ok_or_else(no_pet)?;
                        Ok(EffectOutcome {
                            position: Some(pos),
                            ..outcome(&pet)
                        })
                    }
                    DriverEffect::Throw { vx, vy } => {
                        if !world.throw_pet(&pet, *vx, *vy, &self.state.outputs) {
                            return Err(no_pet());
                        }
                        Ok(outcome(&pet))
                    }
                    DriverEffect::WorkStatus(_) => Ok(EffectOutcome::default()),
                }
            }
            Some(NativeCompanion::Badge(badge)) => match effect {
                DriverEffect::Say { text, .. } => {
                    let act = badge.announce_toast("BOT Glance", &compact_bubble_text(text, 72));
                    let _ = self.state.actions_tx.send(CompanionAction::from(act));
                    Ok(EffectOutcome::default())
                }
                DriverEffect::Notify { title, text, .. } => {
                    let act = badge.announce_toast(title, text);
                    let _ = self.state.actions_tx.send(CompanionAction::from(act));
                    Ok(EffectOutcome::default())
                }
                DriverEffect::WorkStatus(_) => Ok(EffectOutcome::default()),
                _ => Err(ProtocolError::new(
                    ErrorCode::NoPet,
                    "the badge companion does not support this action",
                )),
            },
            None => Err(no_pet()),
        }
    }
}

// ---------------------------------------------------------------------------
// Wayland Dispatch 实现
// ---------------------------------------------------------------------------

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for WaylandState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_output" => {
                let wl_out: wl_output::WlOutput = registry.bind(name, version.min(4), qh, name);
                let mut info = OutputInfo::new(name, wl_out.clone());
                if let Some(mgr) = &state.xdg_output_mgr {
                    info.xdg_output = Some(mgr.get_xdg_output(&wl_out, qh, name));
                }
                state.outputs.outputs.push(info);
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(index) = state
                    .outputs
                    .outputs
                    .iter()
                    .position(|o| o.global_name == name)
                {
                    let removed = state.outputs.outputs.remove(index);
                    if let Some(xdg) = removed.xdg_output {
                        xdg.destroy();
                    }
                    if removed.wl_output.version() >= 3 {
                        removed.wl_output.release();
                    }
                    state.outputs_dirty = true;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for WaylandState {
    fn event(
        _s: &mut Self,
        _p: &wl_compositor::WlCompositor,
        _e: wl_compositor::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm::WlShm, ()> for WaylandState {
    fn event(
        _s: &mut Self,
        _p: &wl_shm::WlShm,
        _e: wl_shm::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_shm_pool::WlShmPool, ()> for WaylandState {
    fn event(
        _s: &mut Self,
        _p: &wl_shm_pool::WlShmPool,
        _e: wl_shm_pool::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            match &mut state.companion {
                Some(NativeCompanion::Badge(b)) => b.surface.on_buffer_release(proxy),
                Some(NativeCompanion::Pet(w)) => {
                    for inst in &mut w.instances {
                        inst.body_surface.on_buffer_release(proxy);
                        inst.bubble_surface.on_buffer_release(proxy);
                    }
                }
                None => {}
            }
        }
    }
}

impl Dispatch<wl_surface::WlSurface, ()> for WaylandState {
    fn event(
        _s: &mut Self,
        _p: &wl_surface::WlSurface,
        _e: wl_surface::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_region::WlRegion, ()> for WaylandState {
    fn event(
        _s: &mut Self,
        _p: &wl_region::WlRegion,
        _e: wl_region::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrLayerShellV1, ()> for WaylandState {
    fn event(
        _s: &mut Self,
        _p: &ZwlrLayerShellV1,
        _e: <ZwlrLayerShellV1 as Proxy>::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
        let LayerSurfaceEvent::Configure {
            serial,
            width,
            height,
        } = LayerSurfaceEvent::from_wl(event)
        else {
            match &mut state.companion {
                Some(NativeCompanion::Badge(b)) => {
                    state.outputs_dirty |= b.surface.mark_closed(proxy)
                }
                Some(NativeCompanion::Pet(world)) => {
                    for inst in &mut world.instances {
                        state.outputs_dirty |= inst.body_surface.mark_closed(proxy)
                            || inst.bubble_surface.mark_closed(proxy);
                    }
                }
                None => {}
            }
            return;
        };
        match &mut state.companion {
            Some(NativeCompanion::Badge(b)) => {
                if b.surface.matches_layer(proxy) {
                    b.on_configure(serial, width, height);
                }
            }
            Some(NativeCompanion::Pet(w)) => {
                for inst in &mut w.instances {
                    if inst.body_surface.matches_layer(proxy) {
                        inst.on_body_configure(serial, width, height);
                    } else if inst.bubble_surface.matches_layer(proxy) {
                        inst.on_bubble_configure(serial, width, height);
                    }
                }
            }
            None => {}
        }
    }
}

impl Dispatch<ZxdgOutputManagerV1, ()> for WaylandState {
    fn event(
        _s: &mut Self,
        _p: &ZxdgOutputManagerV1,
        _e: <ZxdgOutputManagerV1 as Proxy>::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, u32> for WaylandState {
    fn event(
        state: &mut Self,
        _proxy: &wl_output::WlOutput,
        event: wl_output::Event,
        name: &u32,
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
        let Some(info) = state
            .outputs
            .outputs
            .iter_mut()
            .find(|o| o.global_name == *name)
        else {
            return;
        };
        match event {
            wl_output::Event::Mode {
                flags: WEnum::Value(f),
                width,
                height,
                refresh,
            } if f.contains(wl_output::Mode::Current) => {
                state.outputs_dirty |=
                    !info.has_logical_size && (info.mode_w, info.mode_h) != (width, height);
                info.mode_w = width;
                info.mode_h = height;
                if refresh > 0 {
                    info.refresh_mhz = refresh;
                }
            }
            wl_output::Event::Scale { factor } => {
                state.outputs_dirty |= info.scale != factor.max(1);
                info.scale = factor.max(1);
            }
            wl_output::Event::Name { name } if !name.trim().is_empty() => {
                state.outputs_dirty |= info.connector != name;
                info.connector = name;
            }
            wl_output::Event::Done if info.xdg_output.is_none() => state.outputs_dirty = true,
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, u32> for WaylandState {
    fn event(
        state: &mut Self,
        _proxy: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        name: &u32,
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
        let Some(info) = state
            .outputs
            .outputs
            .iter_mut()
            .find(|o| o.global_name == *name)
        else {
            return;
        };
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => {
                state.outputs_dirty |=
                    !info.has_logical_pos || (info.logical_x, info.logical_y) != (x, y);
                info.logical_x = x;
                info.logical_y = y;
                info.has_logical_pos = true;
            }
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                state.outputs_dirty |=
                    !info.has_logical_size || (info.logical_w, info.logical_h) != (width, height);
                info.logical_w = width;
                info.logical_h = height;
                info.has_logical_size = true;
            }
            zxdg_output_v1::Event::Name { name } if !name.trim().is_empty() => {
                state.outputs_dirty |= info.connector != name;
                info.connector = name;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WaylandState {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _d: &(),
        _c: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                state.focused_surface = Some(surface.clone());
                match &mut state.companion {
                    Some(NativeCompanion::Badge(b)) => {
                        if b.surface.matches_surface(&surface) {
                            b.on_pointer_motion(surface_x, surface_y, &state.outputs);
                        }
                    }
                    Some(NativeCompanion::Pet(w)) => {
                        w.on_pointer_motion(&surface, surface_x, surface_y, &state.outputs);
                    }
                    None => {}
                }
            }
            wl_pointer::Event::Leave { .. } => {
                state.focused_surface = None;
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                let Some(surface) = state.focused_surface.clone() else {
                    return;
                };
                match &mut state.companion {
                    Some(NativeCompanion::Badge(b)) => {
                        if b.surface.matches_surface(&surface) {
                            b.on_pointer_motion(surface_x, surface_y, &state.outputs);
                        }
                    }
                    Some(NativeCompanion::Pet(w)) => {
                        w.on_pointer_motion(&surface, surface_x, surface_y, &state.outputs);
                    }
                    None => {}
                }
            }
            wl_pointer::Event::Button {
                button,
                state: WEnum::Value(btn_state),
                ..
            } => {
                let Some(surface) = state.focused_surface.clone() else {
                    return;
                };
                let pressed = btn_state == wl_pointer::ButtonState::Pressed;
                let action = match &mut state.companion {
                    Some(NativeCompanion::Badge(b)) => {
                        if b.surface.matches_surface(&surface) {
                            b.on_pointer_button(button, pressed, state.dsh_main_available)
                                .map(CompanionAction::from)
                        } else {
                            None
                        }
                    }
                    Some(NativeCompanion::Pet(w)) => w
                        .on_pointer_button(
                            &surface,
                            button,
                            pressed,
                            &state.outputs,
                            state.dsh_main_available,
                            state.ds_bot_bound,
                        )
                        .map(CompanionAction::from),
                    None => None,
                };
                if let Some(a) = action {
                    let _ = state.actions_tx.send(a);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device_manager::WlDataDeviceManager, ()> for WaylandState {
    fn event(
        _s: &mut Self,
        _p: &wl_data_device_manager::WlDataDeviceManager,
        _e: wl_data_device_manager::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for WaylandState {
    fn event(
        state: &mut Self,
        offer: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _d: &(),
        _c: &Connection,
        _q: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            if let Some(slot) = state
                .pending_offers
                .iter_mut()
                .find(|p| p.offer.id() == offer.id())
            {
                slot.mimes.push(mime_type);
            }
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for WaylandState {
    fn event(
        state: &mut Self,
        _dev: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _d: &(),
        conn: &Connection,
        _q: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::DataOffer { id } => {
                state.pending_offers.push(PendingOffer {
                    offer: id,
                    mimes: Vec::new(),
                });
            }
            wl_data_device::Event::Selection { id: Some(offer) } => {
                // 此客户端只接收拖放，不持有剪贴板 offer。
                state.pending_offers.retain(|p| p.offer != offer);
                offer.destroy();
            }
            wl_data_device::Event::Enter { serial, id, .. } => {
                state.cancel_dnd();
                let Some(offer) = id else { return };
                let chosen = state
                    .pending_offers
                    .iter()
                    .position(|p| p.offer == offer)
                    .map(|index| state.pending_offers.swap_remove(index))
                    .and_then(|p| {
                        ["text/uri-list", "text/plain;charset=utf-8", "text/plain"]
                            .into_iter()
                            .find(|m| p.mimes.iter().any(|x| x == m))
                            .map(str::to_owned)
                    });
                offer.accept(serial, chosen.clone());
                if offer.version() >= 3 {
                    offer.set_actions(
                        wl_data_device_manager::DndAction::Copy,
                        wl_data_device_manager::DndAction::Copy,
                    );
                }
                state.active_dnd_offer = Some(offer);
                state.active_dnd_mime = chosen;
            }
            wl_data_device::Event::Leave => state.cancel_dnd(),
            wl_data_device::Event::Drop => {
                let Some(mime) = state.active_dnd_mime.take() else {
                    state.cancel_dnd();
                    return;
                };
                let Some(offer) = state.active_dnd_offer.take() else {
                    return;
                };
                if let Some((read_fd, write_fd)) = make_pipe() {
                    offer.receive(mime.clone(), write_fd.as_fd());
                    drop(write_fd);
                    let _ = conn.flush();
                    let tx = state.drop_tx.clone();
                    let _ = std::thread::Builder::new()
                        .name("dnd-read".to_owned())
                        .stack_size(128 * 1024)
                        .spawn(move || {
                            let mut file = std::fs::File::from(read_fd);
                            let mut buf = Vec::new();
                            let _ = file.by_ref().take(65536).read_to_end(&mut buf);
                            let raw = String::from_utf8_lossy(&buf).into_owned();
                            if mime == "text/uri-list" {
                                let paths: Vec<PathBuf> = raw
                                    .lines()
                                    .map(str::trim)
                                    .filter(|l| !l.is_empty() && !l.starts_with('#'))
                                    .filter_map(decode_file_uri)
                                    .collect();
                                if !paths.is_empty() {
                                    let _ = tx.send((None, paths));
                                }
                            } else {
                                let trimmed = raw.trim().to_owned();
                                if !trimmed.is_empty() {
                                    let _ = tx.send((Some(trimmed), Vec::new()));
                                }
                            }
                        });
                    if offer.version() >= 3 {
                        offer.finish();
                    }
                }
                offer.destroy();
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(WaylandState, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

fn is_would_block(err: &wayland_client::backend::WaylandError) -> bool {
    matches!(
        err,
        wayland_client::backend::WaylandError::Io(io_err)
            if io_err.kind() == std::io::ErrorKind::WouldBlock
    )
}

fn make_pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [0i32; 2];
    // SAFETY: `pipe2` 向 2 元素有效栈数组写入新文件描述符对。
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return None;
    }
    // SAFETY: `pipe2` 返回 0 时 `fds[0]` 与 `fds[1]` 均为合法独立 fd。
    let r = unsafe { OwnedFd::from_raw_fd(fds[0]) };
    // SAFETY: 同上。
    let w = unsafe { OwnedFd::from_raw_fd(fds[1]) };
    Some((r, w))
}

fn decode_file_uri(line: &str) -> Option<PathBuf> {
    let rest = line.strip_prefix("file://")?;
    let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
    if !path_part.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(path_part.len());
    let src = path_part.as_bytes();
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'%' && i + 2 < src.len() {
            if let Ok(hex) = std::str::from_utf8(&src[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    bytes.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        bytes.push(src[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8_lossy(&bytes).into_owned()))
}
