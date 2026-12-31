//! 原生 Wayland `data-control` 协议客户端。
//!
//! 独立事件线程连接 `$WAYLAND_DISPLAY`，优先绑定 staging 的
//! `ext_data_control_manager_v1`，回退到 wlr 的 `zwlr_data_control_manager_v1`。
//! 负责监听选区变化并抓取内容，以及通过 data source 提供自写选区。

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_callback;
use wayland_client::protocol::wl_registry;
use wayland_client::protocol::wl_seat;
use wayland_client::{delegate_noop, event_created_child, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1,
    ext_data_control_source_v1,
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1, zwlr_data_control_manager_v1, zwlr_data_control_offer_v1,
    zwlr_data_control_source_v1,
};

use super::Inner;

/// 已创建但尚未收到 `cancelled` 的 data source，需保持 proxy 存活。
pub(crate) enum SourceProxy {
    Ext(ext_data_control_source_v1::ExtDataControlSourceV1),
    Wlr(zwlr_data_control_source_v1::ZwlrDataControlSourceV1),
}

impl SourceProxy {
    pub(crate) fn protocol_id(&self) -> u32 {
        match self {
            Self::Ext(source) => source.id().protocol_id(),
            Self::Wlr(source) => source.id().protocol_id(),
        }
    }
}

/// 在 RPC 线程中向 Wayland 线程创建 data source 并设置选区。
#[derive(Clone)]
pub(crate) enum SelectionController {
    Ext {
        manager: ext_data_control_manager_v1::ExtDataControlManagerV1,
        device: ext_data_control_device_v1::ExtDataControlDeviceV1,
        conn: Connection,
        qh: QueueHandle<WaylandState>,
        sources: Arc<Mutex<Vec<SourceProxy>>>,
    },
    Wlr {
        manager: zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
        device: zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
        conn: Connection,
        qh: QueueHandle<WaylandState>,
        sources: Arc<Mutex<Vec<SourceProxy>>>,
    },
}

impl SelectionController {
    pub(crate) fn set_selection(&self, mimes: &[String]) -> Result<(), String> {
        match self {
            Self::Ext {
                manager,
                device,
                conn,
                qh,
                sources,
            } => {
                let source = manager.create_data_source(qh, ());
                for mime in mimes {
                    source.offer(mime.clone());
                }
                device.set_selection(Some(&source));
                sources
                    .lock()
                    .expect("clipboard sources lock poisoned")
                    .push(SourceProxy::Ext(source));
                conn.flush()
                    .map_err(|err| format!("Wayland flush failed: {err}"))
            }
            Self::Wlr {
                manager,
                device,
                conn,
                qh,
                sources,
            } => {
                let source = manager.create_data_source(qh, ());
                for mime in mimes {
                    source.offer(mime.clone());
                }
                device.set_selection(Some(&source));
                sources
                    .lock()
                    .expect("clipboard sources lock poisoned")
                    .push(SourceProxy::Wlr(source));
                conn.flush()
                    .map_err(|err| format!("Wayland flush failed: {err}"))
            }
        }
    }

    /// 发送一次 sync 请求，唤醒阻塞在事件队列上的 Wayland 线程。
    pub(crate) fn wake(&self) -> Result<(), String> {
        match self {
            Self::Ext { conn, qh, .. } | Self::Wlr { conn, qh, .. } => {
                conn.display().sync(qh, ());
                conn.flush()
                    .map_err(|err| format!("Wayland flush failed: {err}"))
            }
        }
    }
}

/// 规范化 MIME 为 `(base, compact)`：均小写、去空白。
pub fn normalize_mime_parts(mime: &str) -> (String, String) {
    let compact: String = mime
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    let base = compact.split(';').next().unwrap_or("").to_owned();
    (base, compact)
}

/// 按优先级选择 MIME：
/// 图片 `image/png` > `image/webp` > `image/jpeg`；
/// 文本 `text/uri-list` > `text/plain;charset=utf-8` > `text/plain` > `UTF8_STRING`。
pub fn pick_mime(mimes: &[String]) -> Option<String> {
    for want in ["image/png", "image/webp", "image/jpeg"] {
        if let Some(mime) = mimes
            .iter()
            .find(|mime| normalize_mime_parts(mime).0 == want)
        {
            return Some(mime.clone());
        }
    }
    if let Some(mime) = mimes
        .iter()
        .find(|mime| normalize_mime_parts(mime).0 == "text/uri-list")
    {
        return Some(mime.clone());
    }
    if let Some(mime) = mimes.iter().find(|mime| {
        let (base, compact) = normalize_mime_parts(mime);
        base == "text/plain"
            && compact
                .split(';')
                .skip(1)
                .any(|param| param == "charset=utf-8" || param == "charset=utf8")
    }) {
        return Some(mime.clone());
    }
    if let Some(mime) = mimes
        .iter()
        .find(|mime| normalize_mime_parts(mime).0 == "text/plain")
    {
        return Some(mime.clone());
    }
    if let Some(mime) = mimes
        .iter()
        .find(|mime| normalize_mime_parts(mime).0 == "utf8_string")
    {
        return Some(mime.clone());
    }
    None
}

struct OfferEntry<P> {
    proxy: P,
    mimes: Vec<String>,
}

pub(crate) struct WaylandState {
    inner: Arc<Inner>,
    offers_ext: HashMap<u32, OfferEntry<ext_data_control_offer_v1::ExtDataControlOfferV1>>,
    offers_wlr: HashMap<u32, OfferEntry<zwlr_data_control_offer_v1::ZwlrDataControlOfferV1>>,
}

impl WaylandState {
    fn new(inner: Arc<Inner>) -> Self {
        Self {
            inner,
            offers_ext: HashMap::new(),
            offers_wlr: HashMap::new(),
        }
    }

    fn spawn_capture(&self, mime: String, reader: std::io::PipeReader) {
        let inner = self.inner.clone();
        if !inner.try_begin_capture() {
            return;
        }
        let started = Instant::now();
        let timeout = inner.read_timeout();
        let max_bytes = inner.max_capture_bytes();
        let spawned = thread::Builder::new()
            .name("nosd-clip-read".to_owned())
            .spawn(move || {
                let mut bytes = Vec::new();
                let mut limited = reader.take((max_bytes as u64).saturating_add(1));
                let mut chunk = [0u8; 16 * 1024];
                let mut failed = false;
                loop {
                    match limited.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(count) => {
                            if started.elapsed() > timeout {
                                failed = true;
                                break;
                            }
                            bytes.extend_from_slice(&chunk[..count]);
                            if bytes.len() > max_bytes {
                                failed = true;
                                break;
                            }
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => {
                            failed = true;
                            break;
                        }
                    }
                }
                inner.end_capture();
                if failed || bytes.len() > max_bytes {
                    return;
                }
                if started.elapsed() > timeout {
                    return;
                }
                inner.ingest_selection(&mime, bytes);
            });
        if spawned.is_err() {
            self.inner.end_capture();
        }
    }

    fn handle_ext_selection(
        &mut self,
        offer: Option<ext_data_control_offer_v1::ExtDataControlOfferV1>,
        conn: &Connection,
    ) {
        let entries = std::mem::take(&mut self.offers_ext);
        let current_id = offer.as_ref().map(|offer| offer.id().protocol_id());
        let mut mimes = Vec::new();
        for (id, entry) in entries {
            if Some(id) == current_id {
                mimes = entry.mimes;
            } else {
                entry.proxy.destroy();
            }
        }
        let Some(offer) = offer else {
            let _ = conn.flush();
            return;
        };
        // 历史关闭时连字节都不读：等 configure 打开后，下一次选区变化才开始采集。
        if !self.inner.capture_enabled() {
            offer.destroy();
            let _ = conn.flush();
            return;
        }
        let Some(mime) = pick_mime(&mimes) else {
            offer.destroy();
            let _ = conn.flush();
            return;
        };
        let Ok((reader, writer)) = std::io::pipe() else {
            offer.destroy();
            let _ = conn.flush();
            return;
        };
        offer.receive(mime.clone(), writer.as_fd());
        offer.destroy();
        let _ = conn.flush();
        drop(writer);
        self.spawn_capture(mime, reader);
    }

    fn handle_wlr_selection(
        &mut self,
        offer: Option<zwlr_data_control_offer_v1::ZwlrDataControlOfferV1>,
        conn: &Connection,
    ) {
        let entries = std::mem::take(&mut self.offers_wlr);
        let current_id = offer.as_ref().map(|offer| offer.id().protocol_id());
        let mut mimes = Vec::new();
        for (id, entry) in entries {
            if Some(id) == current_id {
                mimes = entry.mimes;
            } else {
                entry.proxy.destroy();
            }
        }
        let Some(offer) = offer else {
            let _ = conn.flush();
            return;
        };
        // 与 ext 路径一致：关闭期间不读取选区内容。
        if !self.inner.capture_enabled() {
            offer.destroy();
            let _ = conn.flush();
            return;
        }
        let Some(mime) = pick_mime(&mimes) else {
            offer.destroy();
            let _ = conn.flush();
            return;
        };
        let Ok((reader, writer)) = std::io::pipe() else {
            offer.destroy();
            let _ = conn.flush();
            return;
        };
        offer.receive(mime.clone(), writer.as_fd());
        offer.destroy();
        let _ = conn.flush();
        drop(writer);
        self.spawn_capture(mime, reader);
    }

    fn handle_send(&self, mime: &str, fd: OwnedFd) {
        let Some(bytes) = self.inner.own_selection_bytes(mime) else {
            drop(fd);
            return;
        };
        let spawned = thread::Builder::new()
            .name("nosd-clip-send".to_owned())
            .spawn(move || {
                let mut file = fs::File::from(fd);
                let _ = file.write_all(&bytes);
                let _ = file.flush();
            });
        if spawned.is_err() {
            // fd 已移入闭包，线程创建失败时由闭包析构关闭。
        }
    }
}

delegate_noop!(WaylandState: ignore wl_seat::WlSeat);
delegate_noop!(WaylandState: ignore wl_callback::WlCallback);
delegate_noop!(WaylandState: ignore ext_data_control_manager_v1::ExtDataControlManagerV1);
delegate_noop!(WaylandState: ignore zwlr_data_control_manager_v1::ZwlrDataControlManagerV1);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for WaylandState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ext_data_control_device_v1::ExtDataControlDeviceV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &ext_data_control_device_v1::ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _data: &(),
        conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_device_v1::Event::DataOffer { id } => {
                let key = id.id().protocol_id();
                state.offers_ext.insert(
                    key,
                    OfferEntry {
                        proxy: id,
                        mimes: Vec::new(),
                    },
                );
            }
            ext_data_control_device_v1::Event::Selection { id } => {
                state.handle_ext_selection(id, conn);
            }
            ext_data_control_device_v1::Event::Finished => {
                proxy.destroy();
                let _ = conn.flush();
                state
                    .inner
                    .on_wayland_unavailable(Some("data-control device finished".to_owned()));
            }
            _ => {}
        }
    }

    event_created_child!(WaylandState, ext_data_control_device_v1::ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (
            ext_data_control_offer_v1::ExtDataControlOfferV1,
            ()
        ),
    ]);
}

impl Dispatch<ext_data_control_offer_v1::ExtDataControlOfferV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &ext_data_control_offer_v1::ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
            if let Some(entry) = state.offers_ext.get_mut(&proxy.id().protocol_id()) {
                entry.mimes.push(mime_type);
            }
        }
    }
}

impl Dispatch<ext_data_control_source_v1::ExtDataControlSourceV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &ext_data_control_source_v1::ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        _data: &(),
        conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_source_v1::Event::Send { mime_type, fd } => {
                state.handle_send(&mime_type, fd);
            }
            ext_data_control_source_v1::Event::Cancelled => {
                let id = proxy.id().protocol_id();
                proxy.destroy();
                let _ = conn.flush();
                state.inner.forget_source(id);
            }
            _ => {}
        }
    }
}

impl Dispatch<zwlr_data_control_device_v1::ZwlrDataControlDeviceV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &zwlr_data_control_device_v1::ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        _data: &(),
        conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_device_v1::Event::DataOffer { id } => {
                let key = id.id().protocol_id();
                state.offers_wlr.insert(
                    key,
                    OfferEntry {
                        proxy: id,
                        mimes: Vec::new(),
                    },
                );
            }
            zwlr_data_control_device_v1::Event::Selection { id } => {
                state.handle_wlr_selection(id, conn);
            }
            zwlr_data_control_device_v1::Event::Finished => {
                proxy.destroy();
                let _ = conn.flush();
                state
                    .inner
                    .on_wayland_unavailable(Some("data-control device finished".to_owned()));
            }
            _ => {}
        }
    }

    event_created_child!(WaylandState, zwlr_data_control_device_v1::ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (
            zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
            ()
        ),
    ]);
}

impl Dispatch<zwlr_data_control_offer_v1::ZwlrDataControlOfferV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &zwlr_data_control_offer_v1::ZwlrDataControlOfferV1,
        event: zwlr_data_control_offer_v1::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            if let Some(entry) = state.offers_wlr.get_mut(&proxy.id().protocol_id()) {
                entry.mimes.push(mime_type);
            }
        }
    }
}

impl Dispatch<zwlr_data_control_source_v1::ZwlrDataControlSourceV1, ()> for WaylandState {
    fn event(
        state: &mut Self,
        proxy: &zwlr_data_control_source_v1::ZwlrDataControlSourceV1,
        event: zwlr_data_control_source_v1::Event,
        _data: &(),
        conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_source_v1::Event::Send { mime_type, fd } => {
                state.handle_send(&mime_type, fd);
            }
            zwlr_data_control_source_v1::Event::Cancelled => {
                let id = proxy.id().protocol_id();
                proxy.destroy();
                let _ = conn.flush();
                state.inner.forget_source(id);
            }
            _ => {}
        }
    }
}

/// Wayland 后台线程入口：连接、绑定 data-control 并进入事件循环。
pub(crate) fn run(inner: Arc<Inner>) {
    let conn = match Connection::connect_to_env() {
        Ok(conn) => conn,
        Err(err) => {
            inner.on_wayland_unavailable(Some(format!("Wayland connect failed: {err}")));
            return;
        }
    };
    let (globals, mut queue) = match registry_queue_init::<WaylandState>(&conn) {
        Ok(pair) => pair,
        Err(err) => {
            inner.on_wayland_unavailable(Some(format!(
                "Wayland registry enumeration failed: {err}"
            )));
            return;
        }
    };
    let qh = queue.handle();
    let has_ext = globals.contents().with_list(|list| {
        list.iter()
            .any(|global| global.interface == "ext_data_control_manager_v1")
    });
    let has_wlr = globals.contents().with_list(|list| {
        list.iter()
            .any(|global| global.interface == "zwlr_data_control_manager_v1")
    });
    if !has_ext && !has_wlr {
        inner.on_wayland_unavailable(Some(
            "compositor does not support data-control".to_owned(),
        ));
        return;
    }
    let seat = match globals.bind::<wl_seat::WlSeat, _, _>(&qh, 1..=1, ()) {
        Ok(seat) => seat,
        Err(err) => {
            inner.on_wayland_unavailable(Some(format!("failed to bind wl_seat: {err}")));
            return;
        }
    };
    let mut state = WaylandState::new(inner.clone());
    if has_ext {
        let manager =
            match globals.bind::<ext_data_control_manager_v1::ExtDataControlManagerV1, _, _>(
                &qh,
                1..=1,
                (),
            ) {
                Ok(manager) => manager,
                Err(err) => {
                    inner.on_wayland_unavailable(Some(format!(
                        "failed to bind ext_data_control_manager_v1: {err}"
                    )));
                    return;
                }
            };
        let device = manager.get_data_device(&seat, &qh, ());
        if let Err(err) = queue.roundtrip(&mut state) {
            inner.on_wayland_unavailable(Some(format!("Wayland roundtrip failed: {err}")));
            return;
        }
        let controller = SelectionController::Ext {
            manager,
            device,
            conn: conn.clone(),
            qh: qh.clone(),
            sources: inner.sources.clone(),
        };
        inner.on_wayland_ready("ext", controller);
        dispatch_loop(inner, queue, state);
    } else {
        let manager =
            match globals.bind::<zwlr_data_control_manager_v1::ZwlrDataControlManagerV1, _, _>(
                &qh,
                1..=1,
                (),
            ) {
                Ok(manager) => manager,
                Err(err) => {
                    inner.on_wayland_unavailable(Some(format!(
                        "failed to bind zwlr_data_control_manager_v1: {err}"
                    )));
                    return;
                }
            };
        let device = manager.get_data_device(&seat, &qh, ());
        if let Err(err) = queue.roundtrip(&mut state) {
            inner.on_wayland_unavailable(Some(format!("Wayland roundtrip failed: {err}")));
            return;
        }
        let controller = SelectionController::Wlr {
            manager,
            device,
            conn: conn.clone(),
            qh: qh.clone(),
            sources: inner.sources.clone(),
        };
        inner.on_wayland_ready("wlr", controller);
        dispatch_loop(inner, queue, state);
    }
}

fn dispatch_loop(
    inner: Arc<Inner>,
    mut queue: wayland_client::EventQueue<WaylandState>,
    mut state: WaylandState,
) {
    loop {
        if inner.stop_requested() {
            return;
        }
        match queue.blocking_dispatch(&mut state) {
            Ok(_) => {
                if inner.stop_requested() {
                    return;
                }
            }
            Err(err) => {
                if inner.stop_requested() {
                    return;
                }
                inner.on_wayland_unavailable(Some(format!("Wayland dispatch failed: {err}")));
                return;
            }
        }
    }
}
