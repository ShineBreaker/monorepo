//! 大爆炸实时剪贴板读取器。
//!
//! - 在支持 `ext-data-control-v1` 或 `zwlr-data-control-v1` 的 Wayland 合成器（niri / Sway /
//!   Hyprland / KWin 等）上，通过独立短连接直接实时向合成器读取普通剪贴板最新条目，
//!   彻底绕开无键盘焦点时 GDK 剪贴板的陈旧缓存与空读取问题；
//! - 普通剪贴板始终优先于主选区（Primary Selection）：若剪贴板最新条目是非文本（如刚截的图片），
//!   返回 [`ClipboardRead::NonText`]，不拿陈旧主选区顶替；仅当普通剪贴板完全为空时才回退主选区；
//! - 不支持 `data-control` 的 Wayland 合成器（如 GNOME）与 X11 自动回退到 GDK 剪贴板。

use gtk4::gdk;
use gtk4::prelude::*;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::{self, ExtDataControlManagerV1},
    ext_data_control_offer_v1::{self, ExtDataControlOfferV1},
};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::{self, ZwlrDataControlManagerV1},
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
};

const READ_TIMEOUT: Duration = Duration::from_millis(500);
const MAX_CLIPBOARD_BYTES: usize = 2 * 1024 * 1024;

/// 从剪贴板读到的语义结果。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClipboardRead {
    /// 读到最新有效纯文本（来自普通剪贴板，或普通剪贴板完全为空时回退到的主选区）。
    Text(String),
    /// 普通剪贴板最新条目是非文本（例如图片/文件），不回退陈旧主选区。
    NonText,
    /// 普通剪贴板为空（且回退主选区也为空）。
    Empty,
}

/// 实时 Wayland `data-control` 探测结果。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LiveClipboardOutcome {
    Ready(ClipboardRead),
    /// 非 Wayland 环境或合成器未暴露 `ext/zwlr-data-control`，需走 GDK 路径。
    Unsupported,
}

/// 在 MIME 列表中按优先级挑选纯文本格式，避开 `text/html` 与二进制图片。
pub fn pick_text_mime(mimes: &[String]) -> Option<&str> {
    const PRIORITY: &[&str] = &[
        "text/plain;charset=utf-8",
        "text/plain",
        "utf8_string",
        "string",
        "text",
    ];
    for wanted in PRIORITY {
        if let Some(found) = mimes.iter().find(|mime| {
            let normalized: String = mime
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .map(|c| c.to_ascii_lowercase())
                .collect();
            normalized == *wanted
        }) {
            return Some(found.as_str());
        }
    }
    None
}

/// 规范化剪贴板纯文本：统一 `\r\n` 为 `\n`，过滤 NUL 与全空白。
pub fn normalize_clipboard_text(raw: &str) -> Option<String> {
    let cleaned = raw.replace("\r\n", "\n").replace('\0', "");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// 在后台线程执行一次实时 Wayland `data-control` 读取，避免阻塞 GTK 主循环，
/// 即使当前剪贴板正由本进程持有也不会死锁。
pub async fn read_wayland_live() -> LiveClipboardOutcome {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return LiveClipboardOutcome::Unsupported;
    }
    let (tx, rx) = async_channel::bounded::<LiveClipboardOutcome>(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(read_wayland_live_blocking());
    });
    rx.recv().await.unwrap_or(LiveClipboardOutcome::Unsupported)
}

fn read_wayland_live_blocking() -> LiveClipboardOutcome {
    let Ok(conn) = Connection::connect_to_env() else {
        return LiveClipboardOutcome::Unsupported;
    };
    if let Some(res) = read_via_ext(&conn) {
        return LiveClipboardOutcome::Ready(res);
    }
    if let Some(res) = read_via_wlr(&conn) {
        return LiveClipboardOutcome::Ready(res);
    }
    LiveClipboardOutcome::Unsupported
}

fn make_nonblocking_pipe() -> Option<(OwnedFd, OwnedFd)> {
    let mut fds = [-1; 2];
    // SAFETY: `fds` points to a valid 2-element `c_int` array; `pipe2` initializes both descriptors
    // on success, which are immediately wrapped in `OwnedFd` so neither can leak.
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) };
    if rc != 0 {
        return None;
    }
    // SAFETY: `pipe2` returned 0, so `fds[0]` and `fds[1]` are freshly created valid open FDs.
    unsafe { Some((OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))) }
}

fn read_fd_with_timeout(fd: OwnedFd, timeout: Duration, max_bytes: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    let deadline = Instant::now() + timeout;
    let raw_fd = fd.as_raw_fd();

    loop {
        if out.len() >= max_bytes {
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let remain_ms = (deadline - now).as_millis().min(i32::MAX as u128) as i32;
        let mut pfd = libc::pollfd {
            fd: raw_fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `pfd` is a valid stack `pollfd` for 1 descriptor owned by `fd`.
        let ready = unsafe { libc::poll(&mut pfd, 1, remain_ms) };
        if ready < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if ready == 0 {
            break;
        }
        loop {
            let cap = (max_bytes - out.len()).min(buf.len());
            if cap == 0 {
                return out;
            }
            // SAFETY: `raw_fd` is owned by `fd` and `buf[..cap]` is a valid writable slice.
            let n = unsafe { libc::read(raw_fd, buf.as_mut_ptr().cast(), cap) };
            if n > 0 {
                out.extend_from_slice(&buf[..n as usize]);
                continue;
            }
            if n == 0 {
                return out;
            }
            let err = std::io::Error::last_os_error();
            match err.kind() {
                std::io::ErrorKind::Interrupted => continue,
                std::io::ErrorKind::WouldBlock => break,
                _ => return out,
            }
        }
        if (pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
            break;
        }
    }
    out
}

/// 统一按「普通剪贴板优先 → 非文本不顶替 → 仅完全为空时回退主选区」决策并读取。
fn resolve_offers<O: Clone>(
    selection: Option<(&O, &[String])>,
    primary: Option<(&O, &[String])>,
    mut receive_text: impl FnMut(&O, &str) -> Option<String>,
) -> ClipboardRead {
    if let Some((offer, mimes)) = selection {
        if !mimes.is_empty() {
            if let Some(mime) = pick_text_mime(mimes) {
                if let Some(text) = receive_text(offer, mime) {
                    return ClipboardRead::Text(text);
                }
            } else {
                return ClipboardRead::NonText;
            }
        }
    }
    if let Some((offer, mimes)) = primary {
        if let Some(mime) = pick_text_mime(mimes) {
            if let Some(text) = receive_text(offer, mime) {
                return ClipboardRead::Text(text);
            }
        }
    }
    ClipboardRead::Empty
}

// ---------------------------------------------------------------------------
// ext-data-control-v1
// ---------------------------------------------------------------------------

struct ExtState {
    offers: Vec<(ExtDataControlOfferV1, Vec<String>)>,
    selection: Option<ExtDataControlOfferV1>,
    primary: Option<ExtDataControlOfferV1>,
}

impl ExtState {
    fn new() -> Self {
        Self {
            offers: Vec::new(),
            selection: None,
            primary: None,
        }
    }

    fn mimes_for(&self, offer: &ExtDataControlOfferV1) -> &[String] {
        self.offers
            .iter()
            .find(|(o, _)| o.id() == offer.id())
            .map(|(_, m)| m.as_slice())
            .unwrap_or(&[])
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ExtState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for ExtState {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtDataControlManagerV1, ()> for ExtState {
    fn event(
        _: &mut Self,
        _: &ExtDataControlManagerV1,
        _: ext_data_control_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtDataControlOfferV1, ()> for ExtState {
    fn event(
        state: &mut Self,
        offer: &ExtDataControlOfferV1,
        event: ext_data_control_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_data_control_offer_v1::Event::Offer { mime_type } = event {
            if let Some((_, mimes)) = state.offers.iter_mut().find(|(o, _)| o.id() == offer.id()) {
                mimes.push(mime_type);
            }
        }
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for ExtState {
    fn event(
        state: &mut Self,
        _: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_device_v1::Event::DataOffer { id } => {
                state.offers.push((id, Vec::new()));
            }
            ext_data_control_device_v1::Event::Selection { id } => {
                state.selection = id;
            }
            ext_data_control_device_v1::Event::PrimarySelection { id } => {
                state.primary = id;
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(ExtState, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

fn read_via_ext(conn: &Connection) -> Option<ClipboardRead> {
    let (globals, mut queue) = registry_queue_init::<ExtState>(conn).ok()?;
    let qh = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ()).ok()?;
    let mgr: ExtDataControlManagerV1 = globals.bind(&qh, 1..=1, ()).ok()?;
    let device = mgr.get_data_device(&seat, &qh, ());
    let mut state = ExtState::new();
    queue.roundtrip(&mut state).ok()?;

    let sel_pair = state.selection.as_ref().map(|o| (o, state.mimes_for(o)));
    let pri_pair = state.primary.as_ref().map(|o| (o, state.mimes_for(o)));

    let result = resolve_offers(sel_pair, pri_pair, |offer, mime| {
        let (read_fd, write_fd) = make_nonblocking_pipe()?;
        offer.receive(mime.to_owned(), write_fd.as_fd());
        drop(write_fd);
        conn.flush().ok()?;
        let bytes = read_fd_with_timeout(read_fd, READ_TIMEOUT, MAX_CLIPBOARD_BYTES);
        let text = String::from_utf8_lossy(&bytes);
        normalize_clipboard_text(&text)
    });

    for (offer, _) in state.offers {
        offer.destroy();
    }
    device.destroy();
    mgr.destroy();
    let _ = conn.flush();
    Some(result)
}

// ---------------------------------------------------------------------------
// zwlr-data-control-v1
// ---------------------------------------------------------------------------

struct WlrState {
    offers: Vec<(ZwlrDataControlOfferV1, Vec<String>)>,
    selection: Option<ZwlrDataControlOfferV1>,
    primary: Option<ZwlrDataControlOfferV1>,
}

impl WlrState {
    fn new() -> Self {
        Self {
            offers: Vec::new(),
            selection: None,
            primary: None,
        }
    }

    fn mimes_for(&self, offer: &ZwlrDataControlOfferV1) -> &[String] {
        self.offers
            .iter()
            .find(|(o, _)| o.id() == offer.id())
            .map(|(_, m)| m.as_slice())
            .unwrap_or(&[])
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for WlrState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WlrState {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrDataControlManagerV1, ()> for WlrState {
    fn event(
        _: &mut Self,
        _: &ZwlrDataControlManagerV1,
        _: zwlr_data_control_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for WlrState {
    fn event(
        state: &mut Self,
        offer: &ZwlrDataControlOfferV1,
        event: zwlr_data_control_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event {
            if let Some((_, mimes)) = state.offers.iter_mut().find(|(o, _)| o.id() == offer.id()) {
                mimes.push(mime_type);
            }
        }
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for WlrState {
    fn event(
        state: &mut Self,
        _: &ZwlrDataControlDeviceV1,
        event: zwlr_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_data_control_device_v1::Event::DataOffer { id } => {
                state.offers.push((id, Vec::new()));
            }
            zwlr_data_control_device_v1::Event::Selection { id } => {
                state.selection = id;
            }
            zwlr_data_control_device_v1::Event::PrimarySelection { id } => {
                state.primary = id;
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(WlrState, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

fn read_via_wlr(conn: &Connection) -> Option<ClipboardRead> {
    let (globals, mut queue) = registry_queue_init::<WlrState>(conn).ok()?;
    let qh = queue.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ()).ok()?;
    let mgr: ZwlrDataControlManagerV1 = globals.bind(&qh, 1..=2, ()).ok()?;
    let device = mgr.get_data_device(&seat, &qh, ());
    let mut state = WlrState::new();
    queue.roundtrip(&mut state).ok()?;

    let sel_pair = state.selection.as_ref().map(|o| (o, state.mimes_for(o)));
    let pri_pair = state.primary.as_ref().map(|o| (o, state.mimes_for(o)));

    let result = resolve_offers(sel_pair, pri_pair, |offer, mime| {
        let (read_fd, write_fd) = make_nonblocking_pipe()?;
        offer.receive(mime.to_owned(), write_fd.as_fd());
        drop(write_fd);
        conn.flush().ok()?;
        let bytes = read_fd_with_timeout(read_fd, READ_TIMEOUT, MAX_CLIPBOARD_BYTES);
        let text = String::from_utf8_lossy(&bytes);
        normalize_clipboard_text(&text)
    });

    for (offer, _) in state.offers {
        offer.destroy();
    }
    device.destroy();
    mgr.destroy();
    let _ = conn.flush();
    Some(result)
}

// ---------------------------------------------------------------------------
// GDK 回退路径（X11 或不支持 data-control 的 Wayland 合成器）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GdkFormatKind {
    HasText,
    NonTextOnly,
    Empty,
}

fn classify_gdk_formats(
    mimes: &[String],
    has_string_gtype: bool,
    has_any_gtype: bool,
) -> GdkFormatKind {
    if has_string_gtype || pick_text_mime(mimes).is_some() {
        GdkFormatKind::HasText
    } else if !mimes.is_empty() || has_any_gtype {
        GdkFormatKind::NonTextOnly
    } else {
        GdkFormatKind::Empty
    }
}

/// 通过 GDK 读取剪贴板：普通剪贴板优先，非文本不回退主选区，仅完全为空时回退主选区。
pub async fn read_gdk_clipboard(display: &gdk::Display) -> ClipboardRead {
    let clipboard = display.clipboard();
    let formats = clipboard.formats();
    let mimes: Vec<String> = formats.mime_types().iter().map(|s| s.to_string()).collect();
    let gtypes = formats.types();
    let has_string_gtype = formats.contains_type(glib::Type::STRING);

    match classify_gdk_formats(&mimes, has_string_gtype, !gtypes.is_empty()) {
        GdkFormatKind::HasText => {
            if let Ok(Some(text)) = clipboard.read_text_future().await {
                if let Some(clean) = normalize_clipboard_text(text.as_str()) {
                    return ClipboardRead::Text(clean);
                }
            }
        }
        GdkFormatKind::NonTextOnly => {
            return ClipboardRead::NonText;
        }
        GdkFormatKind::Empty => {
            // 某些后端的 formats 可能尚未同步，仍再尝试读一次普通剪贴板文本。
            if let Ok(Some(text)) = clipboard.read_text_future().await {
                if let Some(clean) = normalize_clipboard_text(text.as_str()) {
                    return ClipboardRead::Text(clean);
                }
            }
        }
    }

    let primary = display.primary_clipboard();
    if let Ok(Some(text)) = primary.read_text_future().await {
        if let Some(clean) = normalize_clipboard_text(text.as_str()) {
            return ClipboardRead::Text(clean);
        }
    }
    ClipboardRead::Empty
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_text_mime_prefers_utf8_plain_and_ignores_html_or_images() {
        let mimes = vec![
            "text/html".to_owned(),
            "text/plain".to_owned(),
            "text/plain; charset=UTF-8".to_owned(),
        ];
        assert_eq!(pick_text_mime(&mimes), Some("text/plain; charset=UTF-8"));

        let img_only = vec!["image/png".to_owned(), "image/webp".to_owned()];
        assert_eq!(pick_text_mime(&img_only), None);

        let html_only = vec!["text/html".to_owned()];
        assert_eq!(pick_text_mime(&html_only), None);
    }

    #[test]
    fn resolve_offers_prioritizes_regular_clipboard_and_blocks_primary_on_nontext() {
        let sel_text = vec!["text/plain;charset=utf-8".to_owned()];
        let sel_img = vec!["image/png".to_owned()];
        let pri_text = vec!["text/plain".to_owned()];

        // 普通剪贴板与主选区同时有文本：始终取普通剪贴板最新条目。
        let res = resolve_offers(
            Some((&"sel", &sel_text)),
            Some((&"pri", &pri_text)),
            |tag, _| Some((*tag).to_owned()),
        );
        assert_eq!(res, ClipboardRead::Text("sel".to_owned()));

        // 普通剪贴板是图片（非文本）：绝不回退旧主选区，直接返回 NonText。
        let res = resolve_offers(
            Some((&"sel", &sel_img)),
            Some((&"pri", &pri_text)),
            |tag, _| Some((*tag).to_owned()),
        );
        assert_eq!(res, ClipboardRead::NonText);

        // 仅当普通剪贴板完全为空时才回退主选区。
        let res = resolve_offers(None, Some((&"pri", &pri_text)), |tag, _| {
            Some((*tag).to_owned())
        });
        assert_eq!(res, ClipboardRead::Text("pri".to_owned()));

        // 两者均为空。
        let res = resolve_offers::<&str>(None, None, |_, _| None);
        assert_eq!(res, ClipboardRead::Empty);
    }

    #[test]
    fn classify_gdk_formats_distinguishes_text_nontext_and_empty() {
        assert_eq!(
            classify_gdk_formats(&["image/png".into()], false, false),
            GdkFormatKind::NonTextOnly
        );
        assert_eq!(
            classify_gdk_formats(&["image/png".into(), "text/plain".into()], false, false),
            GdkFormatKind::HasText
        );
        assert_eq!(
            classify_gdk_formats(&[], true, true),
            GdkFormatKind::HasText
        );
        assert_eq!(
            classify_gdk_formats(&[], false, true),
            GdkFormatKind::NonTextOnly
        );
        assert_eq!(
            classify_gdk_formats(&[], false, false),
            GdkFormatKind::Empty
        );
    }

    #[test]
    fn normalize_clipboard_text_handles_crlf_and_blank_strings() {
        assert_eq!(
            normalize_clipboard_text("  第一行\r\n  第二行\r\n"),
            Some("第一行\n  第二行".to_owned())
        );
        assert_eq!(normalize_clipboard_text("   \r\n\t\0  "), None);
    }

    #[test]
    #[ignore = "需要隔离无头 Wayland 合成器（sway）与 wl-copy，禁止触碰宿主剪贴板"]
    fn isolated_wayland_live_clipboard_contract() {
        use std::process::{Command, Stdio};

        assert_eq!(
            std::env::var("BOT_GLANCE_PRIVATE_WAYLAND").as_deref(),
            Ok("1"),
            "必须在隔离 Wayland 合成器中运行，禁止触碰宿主剪贴板"
        );

        let set_clip = |args: &[&str], bytes: &[u8]| {
            let mut child = Command::new("wl-copy")
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn wl-copy");
            {
                use std::io::Write;
                let mut stdin = child.stdin.take().expect("stdin");
                stdin.write_all(bytes).expect("write wl-copy stdin");
            }
            let status = child.wait().expect("wait wl-copy");
            assert!(status.success(), "wl-copy {args:?} failed: {status}");
            std::thread::sleep(Duration::from_millis(80));
        };

        // 1. 主选区有旧词 + 普通剪贴板有新词 -> 必须拿到普通剪贴板最新条目。
        set_clip(&["--primary"], "旧主选区文本".as_bytes());
        set_clip(&[], "最新剪贴板文本".as_bytes());
        assert_eq!(
            read_wayland_live_blocking(),
            LiveClipboardOutcome::Ready(ClipboardRead::Text("最新剪贴板文本".to_owned()))
        );

        // 2. 普通剪贴板最新是非文本（PNG 图片）+ 主选区仍有旧词 -> 必须返回 NonText，绝不拿旧主选区顶替。
        let png_sig: &[u8] = b"\x89PNG\r\n\x1a\n";
        set_clip(&["--type", "image/png"], png_sig);
        assert_eq!(
            read_wayland_live_blocking(),
            LiveClipboardOutcome::Ready(ClipboardRead::NonText)
        );

        // 3. 普通剪贴板清空 + 主选区有文本 -> 仅此时回退主选区。
        let clear = |args: &[&str]| {
            let status = Command::new("wl-copy")
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .expect("wl-copy --clear");
            assert!(status.success(), "wl-copy {args:?} failed: {status}");
            std::thread::sleep(Duration::from_millis(80));
        };
        clear(&["--clear"]);
        assert_eq!(
            read_wayland_live_blocking(),
            LiveClipboardOutcome::Ready(ClipboardRead::Text("旧主选区文本".to_owned()))
        );

        // 4. 两者均清空 -> Empty。
        clear(&["--primary", "--clear"]);
        assert_eq!(
            read_wayland_live_blocking(),
            LiveClipboardOutcome::Ready(ClipboardRead::Empty)
        );
    }
}
