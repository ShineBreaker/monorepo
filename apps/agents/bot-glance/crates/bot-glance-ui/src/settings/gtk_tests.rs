//! 仅在私有 HOME、运行时目录、D-Bus 和虚拟显示中单独执行，使用本地假守护进程。
use super::*;
use bot_glance_core::backend::{BackendDetection, BackendId, PluginState};
use bot_glance_shared::ipc::{
    BackendStatusDto, ClientMessage, DaemonPush, ServerMessage, ToastKindDto,
};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn find<T: IsA<gtk4::Widget>>(root: &gtk4::Widget, predicate: &impl Fn(&T) -> bool) -> Option<T> {
    if let Some(widget) = root.downcast_ref::<T>().filter(|w| predicate(w)) {
        return Some(widget.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = find(&widget, predicate) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}

#[test]
#[ignore = "需要专用 Xvfb 和空的 BOT_GLANCE_UI_TEST_HOME，禁止连接真实桌面"]
fn isolated_settings_and_window_lifecycle() {
    let home = PathBuf::from(std::env::var_os("BOT_GLANCE_UI_TEST_HOME").unwrap());
    assert!(home.is_absolute());
    assert_eq!(std::env::var_os("HOME").unwrap(), home);
    let path = config::config_path().unwrap();
    assert!(path.starts_with(&home) && !path.exists());
    let socket = home.join("ui.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let mut state = UiStateSnapshot::default();
    state.backend_snapshot.statuses.push(BackendStatusDto {
        id: BackendId::parse("sample").unwrap(),
        display_name: "SampleBackend42".into(),
        enabled: true,
        detection: BackendDetection::Stopped,
        plugin_state: PluginState::NotInstalled,
        capabilities: Default::default(),
        bots: vec![],
        bots_error: None,
    });
    let server = std::thread::spawn(move || {
        let (mut peer, _) = listener.accept().unwrap();
        for line in BufReader::new(peer.try_clone().unwrap()).lines() {
            let ClientMessage::UiRequest { id, request } =
                serde_json::from_str(&line.unwrap()).unwrap()
            else {
                continue;
            };
            let ok = !matches!(request, UiRequestKind::ReloadConfig);
            let response = ServerMessage::Response {
                id,
                ok,
                error: None,
                op_error: None,
                state: ok.then(|| state.clone()),
            };
            writeln!(peer, "{}", serde_json::to_string(&response).unwrap()).unwrap();
            if matches!(request, UiRequestKind::PromotePet) {
                return peer;
            }
        }
        panic!("下载完成前连接已关闭");
    });

    let app = gtk4::Application::builder()
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let finished = Rc::new(Cell::new(None));
    app.connect_activate({
        let finished = finished.clone();
        move |app| {
            crate::style::install_shared();
            let shell = crate::start_daemon_ui(app, socket.clone()).unwrap();
            let finished = finished.clone();
            let path = path.clone();
            glib::MainContext::default().spawn_local(async move {
                let settings = &shell.settings;
                settings.open(SettingsPage::Backends);
                glib::timeout_future(Duration::from_millis(500)).await;
                let win = settings.window.borrow().clone().unwrap();
                assert!(
                    find(win.upcast_ref(), &|l: &Label| l.text() == "SampleBackend42").is_some()
                );
                win.close();
                assert!(!settings.is_open());
                settings.open(SettingsPage::Quota);
                assert!(shell.idle_timer.borrow().is_none());
                let thresholds = || {
                    let window = settings.window.borrow().clone().unwrap();
                    find(window.upcast_ref(), &|e: &gtk4::Entry| {
                        e.placeholder_text().as_deref() == Some("20, 5")
                    })
                    .unwrap()
                };
                let entry = thresholds();
                entry.set_text("20, bad");
                entry.emit_activate();
                assert!(!path.exists());
                entry.set_text("15, 5");
                entry.emit_activate();
                glib::timeout_future(Duration::from_millis(300)).await;
                assert_eq!(
                    read_config(&path).unwrap().pet.quota.thresholds,
                    vec![15, 5]
                );
                assert_eq!(settings.banner.text(), i18n::t("wt.settings.reload_failed"));
                std::fs::write(&path, "[ui").unwrap();
                entry.set_text("42");
                entry.emit_activate();
                glib::timeout_future(Duration::from_millis(300)).await;
                assert_eq!(std::fs::read_to_string(&path).unwrap(), "[ui");
                assert_eq!(thresholds().text(), "15, 5");
                assert_eq!(
                    settings.banner.text(),
                    i18n::t("wt.settings.config_read_failed")
                );
                settings.close();
                for _ in 0..2 {
                    shell
                        .big_bang
                        .open_with_text((10, 10, 32, 32), "test".into());
                    shell.big_bang.close();
                    shell.pet_popups.show_about((10, 10), "test".into(), vec![]);
                    shell.pet_popups.close();
                    shell.handle_push(DaemonPush::ShowToast {
                        anchor: (10, 10, 32, 32),
                        title: "test".into(),
                        status: String::new(),
                        kind: ToastKindDto::Done,
                        badge: None,
                        backend: None,
                        bot_id: None,
                        conversation_id: None,
                        session_id: None,
                        duration_secs: 1,
                    });
                }
                glib::timeout_future(Duration::from_millis(1250)).await;
                assert!(!shell.has_open_window());
                assert!(shell.idle_timer.borrow().is_some());
                settings.open(SettingsPage::Companion);
                companion_page::start_download(settings.clone(), |progress| {
                    progress(1, 2);
                    std::thread::sleep(Duration::from_millis(5300));
                    Ok(2)
                });
                settings.close();
                assert!(shell.idle_timer.borrow().is_none());
                glib::timeout_future(Duration::from_millis(5100)).await;
                assert!(settings.downloading());
                while settings.downloading() {
                    glib::timeout_future(Duration::from_millis(10)).await;
                }
                assert!(shell.idle_timer.borrow().is_some());
                finished.set(Some(Instant::now()));
            });
        }
    });
    assert_eq!(app.run_with_args::<&str>(&[]), glib::ExitCode::SUCCESS);
    let elapsed = finished.get().unwrap().elapsed();
    eprintln!("下载完成后正常空闲退出：{elapsed:?}");
    assert!((4.9..6.0).contains(&elapsed.as_secs_f64()));
    drop(server.join().unwrap());
}

#[test]
#[ignore = "需要专用 Xvfb 和空的 BOT_GLANCE_UI_TEST_HOME，禁止连接真实桌面"]
fn companion_dropdown_refreshes_after_new_pet_install() {
    let home = PathBuf::from(std::env::var_os("BOT_GLANCE_UI_TEST_HOME").unwrap());
    assert!(home.is_absolute());
    assert_eq!(std::env::var_os("HOME").unwrap(), home);
    let path = config::config_path().unwrap();
    assert!(path.starts_with(&home) && !path.exists());
    let root = bot_glance_shared::pet::paths::codex_managed_root_with_env(
        &bot_glance_shared::pet::paths::env,
    )
    .unwrap();
    let app = gtk4::Application::builder()
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let finished = Rc::new(Cell::new(false));
    app.connect_activate({
        let finished = finished.clone();
        move |app| {
            crate::style::install_shared();
            let host = SettingsHost::new(app, UiClient::standalone(), Rc::new(|| {}));
            host.open(SettingsPage::Companion);
            let finished = finished.clone();
            let root = root.clone();
            glib::MainContext::default().spawn_local(async move {
                glib::timeout_future(Duration::from_millis(250)).await;
                let has_pet = |want: &str| {
                    let window = host.window.borrow().clone().unwrap();
                    find(window.upcast_ref(), &|dd: &gtk4::DropDown| {
                        dd.model()
                            .and_then(|model| model.downcast::<gtk4::StringList>().ok())
                            .is_some_and(|list| {
                                (0..list.n_items()).any(|index| {
                                    list.string(index)
                                        .is_some_and(|value| value.contains(want))
                                })
                            })
                    })
                    .is_some()
                };
                assert!(!has_pet("TestPet"));
                let pet = root.join("testpet");
                std::fs::create_dir_all(&pet).unwrap();
                std::fs::write(
                    pet.join("pet.json"),
                    r#"{"name":"TestPet","displayName":"TestPet","spritesheetPath":"spritesheet.png"}"#,
                )
                .unwrap();
                std::fs::write(pet.join("spritesheet.png"), b"fixture").unwrap();
                host.refresh_companion();
                glib::timeout_future(Duration::from_millis(250)).await;
                assert!(has_pet("TestPet"));
                host.close();
                finished.set(true);
            });
        }
    });
    assert_eq!(app.run_with_args::<&str>(&[]), glib::ExitCode::SUCCESS);
    assert!(finished.get());
}
