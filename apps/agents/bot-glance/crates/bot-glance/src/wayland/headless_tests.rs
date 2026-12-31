//! Opt-in only: private HOME/runtime, dbus-run-session and a disposable two-output headless Sway.
use super::*;
use bot_glance_dsh_adapter::dsh_client::{BridgeStatus, ConnectError, SessionEvent};
use bot_glance_shared::config::PetPosition;

fn private_runtime() -> PathBuf {
    assert_eq!(std::env::var("WLR_BACKENDS").as_deref(), Ok("headless"));
    assert_eq!(std::env::var("BOT_GLANCE_PRIVATE_SWAY").as_deref(), Ok("1"));
    let root = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    let tmp = std::env::temp_dir().canonicalize().unwrap();
    let root = root.canonicalize().unwrap();
    assert!(root.starts_with(&tmp) && root != tmp);
    assert!(root
        .join(std::env::var_os("WAYLAND_DISPLAY").unwrap())
        .exists());
    for key in ["HOME", "XDG_CONFIG_HOME", "SWAYSOCK"] {
        assert!(PathBuf::from(std::env::var_os(key).unwrap()).starts_with(&root));
    }
    assert!(std::env::var("WAYLAND_DISPLAY")
        .unwrap()
        .starts_with("wayland-"));
    assert!(std::env::var_os("WAYLAND_SOCKET").is_none());
    root
}

fn connect(config: &Config) -> WaylandRuntime {
    private_runtime();
    let (tx, _) = mpsc::unbounded_channel();
    WaylandRuntime::try_connect(config, tx).unwrap()
}

#[tokio::test]
#[ignore = "requires private headless Sway"]
async fn badge_connection_failure() {
    let mut config = Config::default();
    config.pet.mode = "badge".into();
    let mut rt = connect(&config);
    rt.on_bridge_event(&BridgeEvent::Status(BridgeStatus::Failed(
        ConnectError::Disconnected,
    )));
    assert!(rt.describe().contains("look=Error"), "{}", rt.describe());
    rt.on_bridge_event(&BridgeEvent::Status(BridgeStatus::Connected));
    rt.on_bridge_event(&BridgeEvent::Session(SessionEvent::Error {
        session_id: "a".into(),
        title: None,
        message: String::new(),
    }));
    rt.on_bridge_event(&BridgeEvent::Session(SessionEvent::NeedsInput {
        session_id: "b".into(),
        title: None,
        summary: String::new(),
    }));
    assert!(rt.describe().contains("look=Error"));
    rt.on_bridge_event(&BridgeEvent::Session(SessionEvent::Removed {
        session_id: "a".into(),
    }));
    assert!(rt.describe().contains("look=NeedsInput"));
    rt.on_bridge_event(&BridgeEvent::Status(BridgeStatus::Connected));
    assert!(rt.describe().contains("running=1"));
    rt.on_bridge_event(&BridgeEvent::Status(BridgeStatus::Connecting {
        attempt: 1,
    }));
    rt.on_bridge_event(&BridgeEvent::Status(BridgeStatus::Connected));
    assert!(rt.describe().contains("look=Idle running=0"));
}

fn pet_config() -> Config {
    let root = private_runtime().join("test-pet");
    std::fs::create_dir_all(root.join("webm")).unwrap();
    // 测试窗口和输入，不依赖解码成功，也不读取本机素材。
    std::fs::write(root.join("webm/idle.webm"), []).unwrap();
    std::fs::write(
        root.join("config.jsonc"),
        r#"{
            "whisperPrompt": "persona",
            "sleepRefuseTexts": ["refuse"],
            "sleepStartTexts": ["sleep"],
            "sleepEndTexts": ["wake"],
            "chatMemoryRounds": 10,
            "memory": {"provider": "local", "powercontext": {"endpoint": "http://127.0.0.1:9000", "token": "t", "optimizeQuery": false}},
            "whisperModel": {"provider": "", "model": ""},
            "chatModel": {"provider": "", "model": ""},
            "whisperImageEnabled": true,
            "chatImageEnabled": true,
            "chatAnimationEnabled": true,
            "chatImageLimit": 20,
            "notePanelScale": 1,
            "memes": {"a": "desc"},
            "notificationsEnabled": true,
            "notifyWhenFocused": false,
            "clickSoundEnabled": false,
            "nameTooltipEnabled": true,
            "automationSilent": false,
            "confineToScreen": false,
            "trayEnabled": true,
            "environmentCity": "",
            "revealScheme": "dsh",
            "voiceEnabled": false,
            "voiceName": "",
            "voiceVolume": 1,
            "voiceWhisperEnabled": false,
            "voiceTodoEnabled": false,
            "voiceNotifyEnabled": false,
            "speechProvider": "dsh",
            "balanceProvider": "",
            "workStatusTexts": [["think"], ["do"], ["look"], ["wait"], ["done"], ["error"]],
            "physics": {
                "gravity": 1400, "restitution": 0.78, "groundFriction": 2.5,
                "ceilingBounce": true, "throwPower": 1.0, "petCollision": true,
                "hapticEnabled": true, "impactAnimEnabled": true, "tiltGravity": true,
                "shakeThrow": true, "dragSpring": true, "flightTilt": true
            },
            "font": {"family": "candy", "size": 21, "followPet": true},
            "pets": [{
                "name": "test", "id": "main", "size": 240,
                "balanceEnabled": false, "whisperEnabled": false,
                "workStatusEnabled": false, "fixedEnabled": false,
                "display": "desktop",
                "position": {"corner": "top-right", "marginX": 24, "marginY": 100}
            }],
            "menu": [],
            "animations": {
                "idle": ["idle"], "turn": ["idle"], "drag": ["idle"], "clicks": ["idle"],
                "impacts": ["idle"],
                "moves": {
                    "default": {"minDist": 60, "maxDist": 240, "margin": 20, "leadSec": 2, "tailSec": 2},
                    "actions": []
                },
                "categories": [],
                "events": {
                    "balance": ["idle"], "whisper": ["idle"],
                    "workStatus": ["idle"], "sleepTalk": ["idle"]
                }
            },
            "eventsRefreshSec": {"balance": 1800, "whisper": 300, "sleepTalk": 60},
            "animationWeights": {"idle": 10, "turn": 5, "move": 5}
        }"#,
    )
    .unwrap();
    let mut config = Config::default();
    config.pet.mode = "pet".into();
    config.pet.balance_enabled = false;
    config.pet.assets_dir = root.to_str().unwrap().into();
    config
}

fn pet(rt: &WaylandRuntime) -> &pet_surface::NativePetInstance {
    let Some(NativeCompanion::Pet(world)) = &rt.state.companion else {
        panic!("{}", rt.describe());
    };
    &world.instances[0]
}

#[tokio::test]
#[ignore = "需要私有双输出 Sway、隔离的 HOME 和运行目录"]
async fn lost_pet_recovers_without_touching_unrelated_positions() {
    use bot_glance_shared::config::{config_path, save_pet_position};
    let mut config = pet_config();
    let path = config_path().unwrap();
    save_pet_position(&path, "main", -30000, -30000).unwrap();
    save_pet_position(&path, "other", 31, 41).unwrap();
    config.pet.positions = Config::load().unwrap().pet.positions;
    let mut rt = connect(&config);
    pump(&mut rt);
    let positions = Config::load().unwrap().pet.positions;
    assert!(!positions.contains_key("main"));
    assert_eq!(positions["other"], config.pet.positions["other"]);

    let outputs = &rt.state.outputs;
    let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
        unreachable!()
    };
    let area = outputs.outputs[0].rect();
    let valid = (area.x + 120.0, area.y + 95.0);
    assert_eq!(
        world.place_pet_at("main", valid.0, valid.1, outputs),
        Some(valid)
    );
    assert!(Config::load().unwrap().pet.positions.contains_key("main"));
    let mut anchors = Vec::new();
    assert!(rt.sync_popup_anchors(&mut anchors));
    assert_eq!(anchors.len(), 1);
    assert_eq!(anchors[0].body, pet(&rt).body_anchor_rect());
    assert_eq!(anchors[0].output, pet(&rt).body_surface.output_key);
    assert!(!rt.sync_popup_anchors(&mut anchors));
    rt.reset_companion_position();
    assert!(rt.sync_popup_anchors(&mut anchors));
    let reset_home = pet(&rt).body_anchor_rect();
    assert_eq!(anchors[0].body, reset_home);
    assert!(!rt.sync_popup_anchors(&mut anchors));
    pump(&mut rt);
    assert_eq!(pet(&rt).body_anchor_rect(), reset_home);

    let outputs = &rt.state.outputs;
    let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
        unreachable!()
    };
    world
        .place_pet_at("main", 30000.0, 30000.0, outputs)
        .unwrap();
    assert_eq!(pet(&rt).body_anchor_rect(), reset_home);
    let positions = Config::load().unwrap().pet.positions;
    assert!(!positions.contains_key("main"));
    assert_eq!(positions["other"], config.pet.positions["other"]);
}

#[tokio::test]
#[ignore = "requires private headless Sway"]
async fn pet_restores_second_output() {
    let mut config = pet_config();
    let mut rt = connect(&config);
    let key = rt.state.outputs.outputs[1].key(1);
    config.pet.positions.insert(
        "main".into(),
        PetPosition {
            monitor: Some(key.clone()),
            x: 120,
            y: 80,
        },
    );
    rt.rebuild_companion(&config);
    let inst = pet(&rt);
    assert_eq!(inst.body_surface.output_key, key);
    assert_eq!(inst.bubble_surface.output_key, key);
    assert_eq!(
        (inst.body_surface.margin_left, inst.body_surface.margin_top),
        (120, 80)
    );
    let areas = rt.state.outputs.areas();
    let surface = inst.body_surface.surface.clone();
    let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
        unreachable!()
    };
    let outputs = &rt.state.outputs;
    world.on_pointer_motion(&surface, 120.0, 60.0, outputs);
    world.on_pointer_button(&surface, surface::BTN_LEFT, true, outputs, false, false);
    let dx = areas[0].area.x - areas[1].area.x;
    let dy = areas[0].area.y - areas[1].area.y;
    for _ in 0..2 {
        world.on_pointer_motion(&surface, 120.0 + dx, 60.0 + dy, outputs);
    }
    assert_eq!(world.instances[0].body_surface.output_key, areas[0].key);
    assert!(world.instances[0].body_surface.matches_surface(&surface));
    world.on_pointer_button(&surface, surface::BTN_LEFT, false, outputs, false, false);
    assert!(!world.instances[0].body_surface.matches_surface(&surface));
    assert_eq!(
        Config::load().unwrap().pet.positions["main"],
        PetPosition {
            monitor: Some(areas[0].key.clone()),
            x: 120,
            y: 80,
        }
    );
    rt.handle_menu_action("main", "home");
    assert!(!Config::load().unwrap().pet.positions.contains_key("main"));
}

fn set_output(key: &str, action: &str) {
    private_runtime();
    assert!(matches!(key, "HEADLESS-1" | "HEADLESS-2"));
    let status = std::process::Command::new("swaymsg")
        .args(["-q", "output", key, action])
        .status()
        .unwrap();
    assert!(status.success());
}

#[tokio::test]
#[ignore = "requires private headless Sway; run with --test-threads=1"]
async fn pet_sling_crosses_seam_then_hot_unplug() {
    let mut rt = connect(&pet_config());
    let mut areas = rt.state.outputs.areas();
    areas.sort_by(|a, b| a.area.x.total_cmp(&b.area.x));
    let [left, right] = areas.as_slice() else {
        panic!("expected two outputs")
    };
    assert_eq!(left.area.x + left.area.width, right.area.x);
    let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
        unreachable!()
    };
    let outputs = &rt.state.outputs;
    world
        .place_pet_at("main", right.area.x - 180.0, left.area.y + 120.0, outputs)
        .unwrap();
    let surface = world.instances[0].body_surface.surface.clone();
    world.on_pointer_motion(&surface, 120.0, 60.0, outputs);
    for pressed in [true, false, true] {
        world.on_pointer_button(&surface, surface::BTN_LEFT, pressed, outputs, false, false);
    }
    // 单样本不足以触发普通甩抛；只有反向弹射才能向右越过接缝。
    world.on_pointer_motion(&surface, 20.0, 60.0, outputs);
    world.on_pointer_button(&surface, surface::BTN_LEFT, false, outputs, false, false);
    assert_eq!(pet(&rt).body_surface.output_key, left.key);
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        rt.tick_and_render();
        if pet(&rt).body_surface.output_key == right.key {
            break;
        }
    }
    assert_eq!(pet(&rt).body_surface.output_key, right.key);
    assert_eq!(pet(&rt).bubble_surface.output_key, right.key);
    pump(&mut rt);
    set_output(&right.key, "disable");
    pump(&mut rt);
    let count = rt.state.outputs.outputs.len();
    let migrated = pet(&rt).body_surface.output_key.clone();
    let bubble = pet(&rt).bubble_surface.output_key.clone();
    set_output(&right.key, "enable");
    pump(&mut rt);
    assert_eq!(count, 1);
    assert_eq!(migrated, left.key);
    assert_eq!(bubble, left.key);
    assert_eq!(rt.state.outputs.outputs.len(), 2);
    assert_eq!(
        Config::load().unwrap().pet.positions["main"]
            .monitor
            .as_ref(),
        Some(&left.key)
    );
}

fn pump(rt: &mut WaylandRuntime) {
    for _ in 0..3 {
        rt.queue.roundtrip(&mut rt.state).unwrap();
        rt.render_dirty();
    }
    assert!(rt.conn.protocol_error().is_none());
}

#[tokio::test]
#[ignore = "requires private headless Sway"]
async fn badge_drag_menu_and_layer_close() {
    let mut config = Config::default();
    config.pet.mode = "badge".into();
    config.widget.pos_x = 20;
    config.widget.pos_y = 30;
    let mut rt = connect(&config);
    let (tx, mut actions) = mpsc::unbounded_channel();
    rt.state.actions_tx = tx;
    let outputs = &rt.state.outputs;
    let areas = outputs.areas();
    let Some(NativeCompanion::Badge(b)) = &mut rt.state.companion else {
        unreachable!()
    };
    let (x, y, _, _) = b.anchor_rect();
    b.on_pointer_motion(10.0, 10.0, outputs);
    b.on_pointer_button(surface::BTN_LEFT, true, false);
    let sx = areas[1].area.x + 80.0 - f64::from(x);
    let sy = areas[1].area.y + 90.0 - f64::from(y);
    b.on_pointer_motion(sx, sy, outputs);
    b.on_pointer_motion(sx, sy, outputs);
    pump(&mut rt);
    let Some(NativeCompanion::Badge(b)) = &mut rt.state.companion else {
        unreachable!()
    };
    assert!(b.surface.visible);
    b.on_pointer_button(surface::BTN_LEFT, false, false);
    assert_eq!(b.surface.output_key, areas[1].key);
    let saved = Config::load().unwrap().widget;
    assert_eq!(saved.monitor.as_deref(), Some(areas[1].key.as_str()));
    assert_eq!((saved.pos_x, saved.pos_y), (70, 80));
    let Some(BadgeAction::PushUi(menu)) = b.on_pointer_button(surface::BTN_RIGHT, true, false)
    else {
        unreachable!()
    };
    let DaemonPush::ShowContextMenu { items, pet_id, .. } = *menu else {
        unreachable!()
    };
    let old = b.surface.layer_surface.clone();
    <WaylandState as Dispatch<ZwlrLayerSurfaceV1, ()>>::event(
        &mut rt.state,
        &old,
        zwlr_layer_surface_v1::Event::Closed,
        &(),
        &rt.conn,
        &rt.queue.handle(),
    );
    pump(&mut rt);
    let Some(NativeCompanion::Badge(b)) = &rt.state.companion else {
        unreachable!()
    };
    assert!(b.surface.visible && !b.surface.matches_layer(&old));
    for action in ["badge:big_bang", "badge:reset"] {
        assert!(items
            .iter()
            .any(|item| item.action.as_deref() == Some(action)));
        rt.handle_menu_action(&pet_id, action);
    }
    let CompanionAction::PushUi(push) = actions.try_recv().unwrap() else {
        unreachable!()
    };
    assert!(matches!(*push, DaemonPush::OpenBigBang { .. }));
    let saved = Config::load().unwrap().widget;
    assert_eq!((saved.monitor, saved.pos_x, saved.pos_y), (None, -1, -1));
}

#[tokio::test]
#[ignore = "需要私有双输出 Sway、隔离的 HOME 和运行目录"]
async fn pet_at_screen_edge_keeps_requested_surface_geometry() {
    let config = pet_config();
    let mut rt = connect(&config);
    pump(&mut rt);
    let outputs = &rt.state.outputs;
    let area = outputs.outputs[0].rect();
    let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
        unreachable!()
    };
    // 推到右下角贴边：允许部分越出屏幕（只保留最小可达命中区），
    // 此时合成器 arrange 会把 configure 的表面尺寸夹小到屏幕内剩余空间。
    let placed = world
        .place_pet_at(
            "main",
            area.x + area.width - 160.0,
            area.y + area.height - 100.0,
            outputs,
        )
        .unwrap();
    assert!(
        placed.0 + 200.0 > area.x + area.width || placed.1 + 100.0 > area.y + area.height,
        "测试位置应让桌宠越出屏幕边缘：{placed:?}"
    );
    pump(&mut rt);
    let inst = pet(&rt);
    // 规范尺寸（绘制坐标系）不能被贴边时夹小的 configure 覆盖。
    assert_eq!(inst.body_surface.logical_w, 240);
    assert_eq!(inst.body_surface.logical_h, 135);
    // 实际缓冲尺寸按合成器 configure 记录，且不得大于请求尺寸；
    // wlroots/Sway 不夹小贴边层表面，smithay/niri 会（由 surface::configured_size 单测覆盖）。
    assert!(inst.body_surface.configured_w <= inst.body_surface.logical_w);
    assert!(inst.body_surface.configured_h <= inst.body_surface.logical_h);
}

/// 气泡相对宠物本体中心的水平偏差（同一输出本地坐标）。
fn bubble_center_offset(rt: &WaylandRuntime) -> f64 {
    let inst = pet(rt);
    let body_origin = rt
        .state
        .outputs
        .outputs
        .iter()
        .enumerate()
        .find(|(i, o)| o.key(*i) == inst.body_surface.output_key)
        .map(|(_, o)| o.rect().x)
        .unwrap_or(0.0);
    let body = inst.body_anchor_rect();
    let body_cx = body.0 as f64 + f64::from(body.2) / 2.0 - body_origin;
    let bubble_cx =
        f64::from(inst.bubble_surface.margin_left) + f64::from(inst.bubble_surface.logical_w) / 2.0;
    bubble_cx - body_cx
}

/// 推进一步可动画时间片并派发事件（沿用 daemon 主循环的 tick + render 节奏）。
async fn tick_frames(rt: &mut WaylandRuntime, frames: usize, sleep_ms: u64) {
    for _ in 0..frames {
        {
            let outputs = &rt.state.outputs;
            if let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion {
                world.tick(outputs);
            }
        }
        rt.render_dirty();
        rt.queue.roundtrip(&mut rt.state).unwrap();
        rt.render_dirty();
        tokio::time::sleep(std::time::Duration::from_millis(sleep_ms)).await;
    }
}

#[tokio::test]
#[ignore = "需要私有双输出 Sway、隔离的 HOME 和运行目录"]
async fn bubble_follows_pet_during_drag() {
    let config = pet_config();
    let mut rt = connect(&config);
    pump(&mut rt);
    let area = rt.state.outputs.outputs[0].rect();
    {
        let outputs = &rt.state.outputs;
        let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
            unreachable!()
        };
        assert!(world
            .place_pet_at("main", area.x + 200.0, area.y + 260.0, outputs)
            .is_some());
        assert!(world.say("main", "正在处理任务呢".into(), None, Some(60_000), false));
    }
    pump(&mut rt);
    assert!(pet(&rt).bubble_surface.visible, "气泡应已显示");
    let before = bubble_center_offset(&rt).abs();
    {
        let surface = pet(&rt).body_surface.surface.clone();
        let outputs = &rt.state.outputs;
        let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
            unreachable!()
        };
        world.on_pointer_motion(&surface, 120.0, 80.0, outputs);
        world.on_pointer_button(&surface, surface::BTN_LEFT, true, outputs, false, false);
        world.on_pointer_motion(&surface, 240.0, 80.0, outputs);
        world.on_pointer_motion(&surface, 360.0, 80.0, outputs);
    }
    assert!(
        bubble_center_offset(&rt).abs() <= 2.0,
        "拖拽中气泡应跟随宠物居中（拖拽前偏差 {before}）"
    );
    {
        let surface = pet(&rt).body_surface.surface.clone();
        let outputs = &rt.state.outputs;
        let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
            unreachable!()
        };
        world.on_pointer_button(&surface, surface::BTN_LEFT, false, outputs, false, false);
    }
    tick_frames(&mut rt, 150, 6).await;
    pump(&mut rt);
    assert!(pet(&rt).bubble_surface.visible, "气泡应仍然可见");
    assert!(
        bubble_center_offset(&rt).abs() <= 2.0,
        "松手后气泡仍应跟随宠物居中：偏差 {}",
        bubble_center_offset(&rt)
    );
}

#[tokio::test]
#[ignore = "需要私有双输出 Sway、隔离的 HOME 和运行目录"]
async fn bubble_reshown_after_hide_keeps_following_pet() {
    let config = pet_config();
    let mut rt = connect(&config);
    pump(&mut rt);
    let area = rt.state.outputs.outputs[0].rect();
    {
        let outputs = &rt.state.outputs;
        let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
            unreachable!()
        };
        assert!(world
            .place_pet_at("main", area.x + 200.0, area.y + 260.0, outputs)
            .is_some());
        // 短命气泡：过一会儿自动隐藏（hide 会把 configured 复位）。
        assert!(world.say("main", "正在处理任务呢".into(), None, Some(500), false));
    }
    pump(&mut rt);
    assert!(pet(&rt).bubble_surface.visible, "气泡应先显示");
    tick_frames(&mut rt, 120, 8).await;
    pump(&mut rt);
    assert!(!pet(&rt).bubble_surface.visible, "短命气泡应已隐藏");
    {
        let outputs = &rt.state.outputs;
        let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
            unreachable!()
        };
        assert!(world.throw_pet("main", 900.0, -400.0, outputs));
    }
    // 飞行途中重新显示同样文字的气泡（尺寸不变）。
    tick_frames(&mut rt, 1, 0).await;
    {
        let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
            unreachable!()
        };
        assert!(world.say("main", "正在处理任务呢".into(), None, Some(60_000), false));
    }
    tick_frames(&mut rt, 120, 6).await;
    pump(&mut rt);
    let inst = pet(&rt);
    assert!(inst.bubble_surface.visible, "重显后气泡应可见");
    assert!(
        bubble_center_offset(&rt).abs() <= 2.0,
        "重显后的气泡应跟随宠物居中：偏差 {}",
        bubble_center_offset(&rt)
    );
}

#[tokio::test]
#[ignore = "需要私有双输出 Sway、隔离的 HOME 和运行目录"]
async fn hidden_bubble_survives_config_reload_without_protocol_error() {
    let config = pet_config();
    let mut rt = connect(&config);
    pump(&mut rt);
    {
        let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
            unreachable!()
        };
        assert!(world.say("main", "正在处理任务呢".into(), None, Some(200), false));
    }
    pump(&mut rt);
    assert!(pet(&rt).bubble_surface.visible, "气泡应先显示");
    tick_frames(&mut rt, 100, 8).await;
    pump(&mut rt);
    assert!(!pet(&rt).bubble_surface.visible, "短命气泡应已隐藏");

    // 落定后写回位置会触发配置热重载，重装 layer 时不能对已隐藏的气泡裸提交。
    {
        let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
            unreachable!()
        };
        world.apply_config(&config);
    }
    pump(&mut rt);
    assert!(
        rt.describe().contains("companion: pet"),
        "连接断掉会退回无桌宠"
    );
    assert!(!pet(&rt).bubble_surface.visible, "隐藏的气泡不应被错误显示");
    // 重载后气泡仍能按完整 layer 状态重新显示。
    {
        let Some(NativeCompanion::Pet(world)) = &mut rt.state.companion else {
            unreachable!()
        };
        assert!(world.say("main", "重载后仍在".into(), None, None, false));
    }
    pump(&mut rt);
    assert!(pet(&rt).bubble_surface.visible, "重载后气泡应能重新显示");
}
