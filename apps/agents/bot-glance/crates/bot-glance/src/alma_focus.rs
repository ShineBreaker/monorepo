//! 通过标准 Wayland 协议 `zwlr_foreign_toplevel_manager_v1` 激活 Alma 主窗口。
//!
//! xdg-activation token 已随启动环境传给 Alma，但运行中的 Alma 收到第二实例消息后把窗口聚焦
//! 推入主线程事件队列再执行，GDK 的 startup_notification_id 在回调返回时就已清零，导致实际
//! 聚焦时用的是旧 serial，被合成器拒绝。这里改用 wlroots 系/niri 等合成器普遍实现的
//! foreign-toplevel 管理协议直接请求激活 Alma 窗口；协议不可用时静默失败，不依赖任何
//! 特定合成器 CLI。

use wayland_client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry, wl_seat::WlSeat},
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{Event as HandleEvent, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self, Event as ManagerEvent, ZwlrForeignToplevelManagerV1},
};

#[derive(Default)]
struct FocusState {
    toplevels: Vec<ToplevelInfo>,
}

struct ToplevelInfo {
    handle: ZwlrForeignToplevelHandleV1,
    app_id: String,
    title: String,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for FocusState {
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

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for FocusState {
    fn event(
        state: &mut Self,
        _proxy: &ZwlrForeignToplevelManagerV1,
        event: ManagerEvent,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let ManagerEvent::Toplevel { toplevel } = event {
            state.toplevels.push(ToplevelInfo {
                handle: toplevel,
                app_id: String::new(),
                title: String::new(),
            });
        }
    }

    wayland_client::event_created_child!(FocusState, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for FocusState {
    fn event(
        state: &mut Self,
        proxy: &ZwlrForeignToplevelHandleV1,
        event: HandleEvent,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        let Some(info) = state
            .toplevels
            .iter_mut()
            .find(|info| info.handle.id() == proxy.id())
        else {
            return;
        };
        match event {
            HandleEvent::AppId { app_id } => info.app_id = app_id,
            HandleEvent::Title { title } => info.title = title,
            HandleEvent::Closed => {
                state
                    .toplevels
                    .retain(|info| info.handle.id() != proxy.id());
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for FocusState {
    fn event(
        _state: &mut Self,
        _proxy: &WlSeat,
        _event: <WlSeat as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

/// Alma 窗口的优先级分数：排除 Settings/Quick Chat 等附属窗口，主窗口优先（标题含应用名）。
fn score(app_id: &str, title: &str) -> Option<(u8, u8)> {
    let app = app_id.trim().to_ascii_lowercase();
    if !(app == "alma" || app == "org.alma" || app.ends_with(".alma")) {
        return None;
    }
    let title_lower = title.to_ascii_lowercase();
    Some((
        u8::from(title_lower != "settings"),
        u8::from(title_lower.contains("alma")),
    ))
}

/// 尝试用 foreign-toplevel 管理协议激活 Alma 主窗口。
///
/// 返回 `Ok(true)` 表示已发送激活请求；`Ok(false)` 表示协议可用但当前没有 Alma 窗口；
/// `Err` 表示合成器不支持该协议或连接失败（调用方不应重试）。
pub(crate) fn activate_alma_window() -> Result<bool, String> {
    let conn = Connection::connect_to_env().map_err(|error| error.to_string())?;
    let (globals, mut queue) =
        registry_queue_init::<FocusState>(&conn).map_err(|error| error.to_string())?;
    let qh = queue.handle();
    let _manager: ZwlrForeignToplevelManagerV1 = globals
        .bind(&qh, 1..=3, ())
        .map_err(|error| error.to_string())?;
    let seat: WlSeat = globals
        .bind(&qh, 1..=1, ())
        .map_err(|error| error.to_string())?;
    let mut state = FocusState::default();
    // 第一次往返拿到 manager 已通告的 toplevel handle 列表，第二次拿到每个 handle 的初始属性。
    queue
        .roundtrip(&mut state)
        .map_err(|error| error.to_string())?;
    queue
        .roundtrip(&mut state)
        .map_err(|error| error.to_string())?;
    let Some(best) = state
        .toplevels
        .iter()
        .filter_map(|info| score(&info.app_id, &info.title).map(|score| (score, info)))
        .max_by_key(|(score, _)| *score)
        .map(|(_, info)| info)
    else {
        return Ok(false);
    };
    best.handle.activate(&seat);
    conn.flush().map_err(|error| error.to_string())?;
    // 一次往返确保激活请求已被合成器处理，再断开连接。
    queue
        .roundtrip(&mut state)
        .map_err(|error| error.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::score;

    #[test]
    fn alma_window_scoring_skips_settings_and_prefers_main_window() {
        assert_eq!(score("alma", "Alma"), Some((1, 1)));
        assert_eq!(score("alma", "Thread — Alma"), Some((1, 1)));
        assert_eq!(score("alma", "Settings"), Some((0, 0)));
        assert_eq!(score("org.alma", "Alma"), Some((1, 1)));
        assert_eq!(score("kitty", "Alma"), None);
    }
}
