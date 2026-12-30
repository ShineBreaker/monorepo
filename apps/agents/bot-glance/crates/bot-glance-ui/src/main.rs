//! `bot-glance-ui` 按需 GTK4 交互前端入口。
//!
//! 仅在用户打开设置中心、快捷输入、大爆炸、提醒条或桌宠菜单时由常驻守护进程 `bot-glance`
//! 按需拉起；强制启用 `GDK_DISABLE=gl,vulkan` + `GSK_RENDERER=cairo` + `MALLOC_ARENA_MAX=2`
//! 使用软件渲染；所有窗口关闭且素材下载完成后，空闲 5 秒退出。GTK 的间接动态依赖取决于发行版。

pub mod big_bang;
pub mod clipboard;
pub mod displays;
pub mod download;
pub mod icons;
pub mod ipc_client;
pub mod pet_popups;
pub mod petdex_client;
pub mod prompt_panel;
pub mod settings;
pub mod style;
pub mod toast;
pub mod tokenizer;
pub mod wrap_layout;

use crate::big_bang::BigBangHost;
use crate::ipc_client::UiClient;
use crate::pet_popups::PetPopupsHost;
use crate::prompt_panel::PromptHost;
use crate::settings::{SettingsHost, SettingsPage};
use crate::toast::{ToastHost, ToastRequest};
use bot_glance_core::i18n;
use bot_glance_shared::config;
use bot_glance_shared::ipc::{control_socket_path, DaemonPush, PopupAnchor};
use gtk4::prelude::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const IDLE_EXIT_SECS: u64 = 5;

#[derive(Debug)]
enum LaunchMode {
    Daemon { socket: PathBuf },
    StandaloneSettings { page: SettingsPage },
    StandalonePrompt,
    StandaloneBigBang { text: String },
}

fn parse_args() -> LaunchMode {
    let mut args = std::env::args().skip(1);
    let mut socket: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--control-socket" => {
                if let Some(val) = args.next() {
                    socket = Some(PathBuf::from(val));
                }
            }
            "--standalone-settings" => {
                let page = args
                    .next()
                    .map(|p| SettingsPage::from_name(&p))
                    .unwrap_or(SettingsPage::Backends);
                return LaunchMode::StandaloneSettings { page };
            }
            "--standalone-prompt" => return LaunchMode::StandalonePrompt,
            "--standalone-bigbang" => {
                let text = args.next().unwrap_or_else(|| {
                    "BOT Glance 双进程重构：常驻守护进程零 GTK，按需 UI 关窗即退".to_owned()
                });
                return LaunchMode::StandaloneBigBang { text };
            }
            _ => {}
        }
    }
    LaunchMode::Daemon {
        socket: socket.unwrap_or_else(control_socket_path),
    }
}

fn ensure_lightweight_gtk_env() {
    if std::env::var_os("GDK_DISABLE").is_none() {
        std::env::set_var("GDK_DISABLE", "gl,vulkan");
    }
    if std::env::var_os("GSK_RENDERER").is_none() {
        std::env::set_var("GSK_RENDERER", "cairo");
    }
    if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
        std::env::set_var("MALLOC_ARENA_MAX", "2");
    }
}

fn refresh_locale() {
    let cfg_path = config::config_path().unwrap_or_default();
    let env_lookup = |k: &str| std::env::var(k).ok();
    i18n::set_active(i18n::resolve_process_locale(&env_lookup, &cfg_path));
}

fn main() -> glib::ExitCode {
    // 不打开窗口或连接守护进程。使用与设置页相同的发行版图像加载器，并立即退出。
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--rasterize-icon")) {
        use std::io::Write;
        let Some(path) = std::env::args_os().nth(2) else {
            return glib::ExitCode::FAILURE;
        };
        let rendered = gtk4::gdk_pixbuf::Pixbuf::from_file_at_scale(path, 256, 256, true)
            .and_then(|pix| pix.save_to_bufferv("png", &[]));
        return match rendered {
            Ok(bytes) if std::io::stdout().write_all(&bytes).is_ok() => glib::ExitCode::SUCCESS,
            _ => glib::ExitCode::FAILURE,
        };
    }
    ensure_lightweight_gtk_env();
    refresh_locale();
    let mode = Rc::new(RefCell::new(Some(parse_args())));
    let standalone_keepalive: Rc<RefCell<Option<Box<dyn std::any::Any>>>> =
        Rc::new(RefCell::new(None));
    // 非单实例标志：由守护进程严格管理唯一 UI 子进程，支持离线独立预览窗口并行测试。
    let app = gtk4::Application::builder()
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    app.connect_activate({
        let standalone_keepalive = Rc::clone(&standalone_keepalive);
        move |application| {
            let Some(launch_mode) = mode.borrow_mut().take() else {
                return;
            };
            style::install_shared();
            gtk4::Window::set_default_icon_name("bot-glance");

            if !matches!(launch_mode, LaunchMode::Daemon { .. }) {
                application.set_inactivity_timeout((IDLE_EXIT_SECS * 1000) as u32);
            }
            match launch_mode {
                LaunchMode::StandaloneSettings { page } => {
                    let client = UiClient::standalone();
                    let host = SettingsHost::new(application, client, Rc::new(|| {}));
                    host.open(page);
                    *standalone_keepalive.borrow_mut() = Some(Box::new(host));
                }
                LaunchMode::StandalonePrompt => {
                    let client = UiClient::standalone();
                    let host = PromptHost::new(
                        application,
                        client,
                        Rc::new(|_| {}),
                        Rc::new(|_| {}),
                        Rc::new(|| {}),
                    );
                    host.open(displays::preview_anchor(), None, Vec::new());
                    *standalone_keepalive.borrow_mut() = Some(Box::new(host));
                }
                LaunchMode::StandaloneBigBang { text } => {
                    let host = BigBangHost::new(application, Rc::new(|_| {}), Rc::new(|| {}));
                    host.open_with_text(displays::preview_anchor(), text);
                    *standalone_keepalive.borrow_mut() = Some(Box::new(host));
                }
                LaunchMode::Daemon { socket } => {
                    start_daemon_ui(application, socket);
                }
            }
        }
    });

    app.run_with_args::<&str>(&[])
}

struct UiShell {
    anchors: RefCell<Vec<PopupAnchor>>,
    settings: Rc<SettingsHost>,
    prompt: Rc<PromptHost>,
    big_bang: Rc<BigBangHost>,
    toast: Rc<ToastHost>,
    pet_popups: Rc<PetPopupsHost>,
    stopping: std::cell::Cell<bool>,
    idle_timer: RefCell<Option<glib::SourceId>>,
    app: gtk4::Application,
    _hold: gio::ApplicationHoldGuard,
}

impl UiShell {
    fn has_open_window(&self) -> bool {
        self.settings.is_open()
            || self.prompt.is_open()
            || self.big_bang.is_open()
            || self.toast.is_open()
            || self.pet_popups.is_open()
    }

    fn shutdown(&self) {
        self.stopping.set(true);
        if !self.settings.downloading() {
            self.app.quit();
        }
    }

    fn sync_idle_exit(self: &Rc<Self>) {
        if let Some(src) = self.idle_timer.take() {
            src.remove();
        }
        if self.stopping.get() {
            self.shutdown();
            return;
        }
        if self.settings.downloading() || self.has_open_window() {
            return;
        }
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(Duration::from_secs(IDLE_EXIT_SECS), move || {
            if let Some(shell) = weak.upgrade() {
                shell.idle_timer.borrow_mut().take();
                if !shell.settings.downloading() && !shell.has_open_window() {
                    shell.app.quit();
                }
            }
        });
        *self.idle_timer.borrow_mut() = Some(id);
    }

    fn handle_push(self: &Rc<Self>, push: DaemonPush) {
        match push {
            DaemonPush::PopupAnchors { anchors } => {
                self.prompt.placement.follow(&anchors);
                self.big_bang.placement.follow(&anchors);
                self.toast.placement.select(&anchors, None);
                self.pet_popups.placement.follow(&anchors);
                self.anchors.replace(anchors);
            }
            DaemonPush::ShowSettings { page } => {
                self.settings.open(SettingsPage::from_name(&page));
            }
            DaemonPush::TogglePrompt {
                pet_id,
                anchor,
                text,
                paths,
                force_open,
            } => {
                self.prompt
                    .placement
                    .select(&self.anchors.borrow(), pet_id.as_deref());
                self.prompt.toggle_or_open(anchor, text, paths, force_open);
            }
            DaemonPush::OpenBigBang {
                pet_id,
                anchor,
                text,
            } => {
                self.big_bang
                    .placement
                    .select(&self.anchors.borrow(), pet_id.as_deref());
                self.big_bang.open(anchor, text);
            }
            DaemonPush::DismissToast { backend, target } => {
                self.toast.dismiss(backend, target.as_deref())
            }
            DaemonPush::ShowToast {
                anchor,
                title,
                status,
                kind,
                badge,
                backend,
                bot_id,
                conversation_id,
                session_id,
                duration_secs,
            } => {
                self.toast.show(ToastRequest {
                    anchor,
                    title,
                    status,
                    kind,
                    badge,
                    backend,
                    bot_id,
                    conversation_id,
                    session_id,
                    duration_secs,
                });
            }
            DaemonPush::ShowContextMenu {
                anchor,
                pet_id,
                items,
            } => {
                self.pet_popups
                    .placement
                    .select(&self.anchors.borrow(), Some(&pet_id));
                self.pet_popups.show_context_menu(anchor, pet_id, items);
            }
            DaemonPush::ShowMemePicker {
                anchor,
                pet_id,
                memes,
            } => {
                self.pet_popups
                    .placement
                    .select(&self.anchors.borrow(), Some(&pet_id));
                self.pet_popups.show_meme_picker(anchor, pet_id, memes);
            }
            DaemonPush::ShowAbout {
                pet_id,
                anchor,
                title,
                lines,
            } => {
                self.pet_popups
                    .placement
                    .select(&self.anchors.borrow(), pet_id.as_deref());
                self.pet_popups.show_about(anchor, title, lines);
            }
            DaemonPush::PromptSubmitted => self.prompt.on_submitted(),
            DaemonPush::PromptFailed { reason } => self.prompt.on_failed(&reason),
            DaemonPush::StateUpdated { state } => {
                self.prompt.on_state_updated(&state);
            }
            DaemonPush::Shutdown => {
                self.shutdown();
            }
        }
    }
}

fn start_daemon_ui(app: &gtk4::Application, socket: PathBuf) -> Option<Rc<UiShell>> {
    let hold = app.hold();
    let shell_slot: Rc<RefCell<Option<Rc<UiShell>>>> = Rc::new(RefCell::new(None));

    let on_push = {
        let slot = Rc::clone(&shell_slot);
        move |event: DaemonPush| {
            if let Some(shell) = slot.borrow().as_ref() {
                shell.handle_push(event);
            }
        }
    };
    let on_disconnect = {
        let slot = Rc::clone(&shell_slot);
        move || {
            if let Some(shell) = slot.borrow().as_ref() {
                shell.shutdown();
            }
        }
    };

    let client = match UiClient::connect(&socket, on_push, on_disconnect) {
        Ok(c) => c,
        Err(error) => {
            eprintln!("bot-glance-ui: {error}");
            app.quit();
            return None;
        }
    };

    let on_activity: Rc<dyn Fn()> = Rc::new({
        let slot = Rc::clone(&shell_slot);
        move || {
            if let Some(shell) = slot.borrow().as_ref() {
                shell.sync_idle_exit();
            }
        }
    });

    let settings = SettingsHost::new(app, client.clone(), Rc::clone(&on_activity));
    let toast = ToastHost::new(app, client.clone(), Rc::clone(&on_activity));
    let pet_popups = PetPopupsHost::new(app, client.clone(), Rc::clone(&on_activity));

    let slot_for_bb = Rc::clone(&shell_slot);
    let big_bang = BigBangHost::new(
        app,
        Rc::new(move |text| {
            if let Some(shell) = slot_for_bb.borrow().as_ref() {
                let anchor = shell.prompt.placement.inherit(&shell.big_bang.placement);
                shell.prompt.open(anchor, Some(text), Vec::new());
            }
        }),
        Rc::clone(&on_activity),
    );

    let slot_for_prompt_bb = Rc::clone(&shell_slot);
    let slot_for_prompt_set = Rc::clone(&shell_slot);
    let prompt = PromptHost::new(
        app,
        client,
        Rc::new(move |text| {
            if let Some(shell) = slot_for_prompt_bb.borrow().as_ref() {
                let anchor = shell.big_bang.placement.inherit(&shell.prompt.placement);
                shell.big_bang.open(anchor, text);
            }
        }),
        Rc::new(move |page| {
            if let Some(shell) = slot_for_prompt_set.borrow().as_ref() {
                shell.settings.open(SettingsPage::from_name(page));
            }
        }),
        Rc::clone(&on_activity),
    );

    let shell = Rc::new(UiShell {
        anchors: RefCell::default(),
        settings,
        prompt,
        big_bang,
        toast,
        pet_popups,
        stopping: std::cell::Cell::new(false),
        idle_timer: RefCell::new(None),
        app: app.clone(),
        _hold: hold,
    });
    shell.sync_idle_exit();
    *shell_slot.borrow_mut() = Some(shell.clone());
    Some(shell)
}
