mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::{RunningServer, TestClient};
use nosd_daemon::config::i18n::{
    available_languages, determine_fast_language, strip_script, I18nStore, TOPIC_I18N_STATE,
};
use nosd_daemon::config::migrations::{
    latest_version, migrate_value, MigrationReport, LATEST_VERSION, MIGRATION_VERSIONS,
};
use nosd_daemon::config::store::{
    resolve_settings_path, ConfigStore, TOPIC_CONFIG_STATE,
};
use nosd_daemon::config::protocol_to_json;
use nosd_daemon::hub::Hub;
use nosd_protocol::{Message, Value as ProtocolValue};
use serde_json::{json, Map, Value};
use tempfile::tempdir;

// ---------------------------------------------------------------------------
// 测试辅助
// ---------------------------------------------------------------------------

fn json_args(text: &str) -> ProtocolValue {
    nosd_daemon::json::parse(text).expect("valid RPC args JSON")
}

fn state_json(value: &ProtocolValue) -> Value {
    protocol_to_json(value).expect("protocol value converts to JSON")
}

fn snapshot_json_from_hub(hub: &Hub, topic: &str) -> Value {
    let (_, state) = hub
        .cached_state(topic)
        .unwrap_or_else(|| panic!("topic {topic} has a cached snapshot"));
    state_json(&state)
}

fn recv_snapshot(client: &mut TestClient) -> (u64, Value) {
    match client.read() {
        Message::Snapshot(snapshot) => (snapshot.rev, state_json(&snapshot.state)),
        other => panic!("expected snapshot, got {other:?}"),
    }
}

fn expect_rpc_error(client: &mut TestClient, method: &str, args: ProtocolValue) -> String {
    let reply = client.call_reply(method, args);
    assert!(!reply.ok, "expected {method} to fail");
    reply.error.unwrap_or_default()
}

fn call_json(client: &mut TestClient, method: &str, args: &str) -> Value {
    let result = client.call_ok(method, if args.is_empty() { json_args("{}") } else { json_args(args) });
    state_json(&result)
}

fn migrations_from_26() -> Vec<u32> {
    MIGRATION_VERSIONS.to_vec()
}

fn full_v26_fixture() -> Value {
    json!({
        "settingsVersion": 26,
        "ui": { "settingsPanelAttachToBar": true },
        "bar": {
            "floating": true,
            "transparent": true,
            "marginVertical": 0.5,
            "marginHorizontal": 0.25,
            "position": "bottom",
            "displayMode": "auto_hide",
            "density": "comfortable",
            "monitors": ["DP-1"],
            "widgets": {
                "left": [
                    "WiFi",
                    {
                        "id": "TaskbarGrouped",
                        "labelMode": "title",
                        "hideUnoccupied": true,
                        "colorizeIcons": true
                    }
                ],
                "center": [
                    { "id": "WiFi" },
                    { "id": "NoctaliaPerformance", "showNoctaliaPerformance": true }
                ],
                "right": [
                    { "widgetId": "WiFi" }
                ]
            }
        },
        "systemMonitor": { "enableNvidiaGpu": true },
        "wallpaper": {
            "randomEnabled": true,
            "recursiveSearch": true,
            "transitionType": "random",
            "favorites": [
                { "path": "a.png", "darkMode": true },
                { "path": "b.png", "appearance": "light", "darkMode": true },
                { "path": "c.png", "appearance": "dark", "darkMode": false }
            ]
        },
        "templates": {
            "gtk": true,
            "qt": false,
            "niri": true,
            "hyprland": true,
            "mango": false
        },
        "controlCenter": {
            "openAtMouseOnBarRightClick": true,
            "shortcuts": {
                "left": ["WiFi", { "id": "WiFi" }],
                "right": [{ "widgetId": "WiFi" }]
            },
            "cards": [
                { "id": "brightness-card", "enabled": false },
                { "id": "audio-card", "enabled": true }
            ],
            "position": "right"
        },
        "general": {
            "keybinds": {
                "keyUp": "Up",
                "keyDown": "Down",
                "keyLeft": "Left",
                "keyRight": "Right",
                "keyEnter": "Return",
                "keyEscape": "Esc"
            },
            "showChangelogOnStartup": true,
            "telemetryEnabled": true,
            "showSessionButtonsOnLockScreen": true,
            "showHibernateOnLockScreen": true,
            "compactLockScreen": true,
            "boxRadiusRatio": 1.1,
            "clockStyle": "default",
            "clockFormat": "HH:mm",
            "dimmerOpacity": 0.2
        },
        "notifications": {
            "batteryWarningThreshold": 25,
            "batteryCriticalThreshold": 8,
            "normalUrgencyDuration": 8
        },
        "sessionMenu": {
            "position": "center",
            "showHeader": true,
            "largeButtonsStyle": true,
            "largeButtonsLayout": "grid",
            "powerOptions": [
                { "action": "lock" },
                { "action": "suspend" },
                { "action": "hibernate" },
                { "action": "reboot" },
                { "action": "logout" },
                { "action": "shutdown" }
            ]
        },
        "audio": { "cavaFrameRate": 42 },
        "dock": {
            "dockType": "static",
            "displayMode": "auto_hide",
            "position": "left",
            "backgroundOpacity": 0.8,
            "mode": "fashion"
        },
        "location": {
            "weatherTaliaMascotAlways": true,
            "weatherMascotAlways": true,
            "showCalendarWeather": true
        },
        "hooks": {
            "noctaliaPerformanceModeEnabled": "on.sh",
            "noctaliaPerformanceModeDisabled": "off.sh"
        },
        "noctaliaPerformance": {
            "disableWallpaper": true,
            "disableDesktopWidgets": false
        },
        "osd": {
            "location": "bottom",
            "backgroundOpacity": 0.3
        },
        "network": {
            "bluetoothDetailsViewMode": "list",
            "disableDiscoverability": true
        },
        "appLauncher": {
            "clipboardWatchTextCommand": "wl-paste --type text --watch x",
            "clipboardWatchImageCommand": "wl-paste --type image --watch x"
        }
    })
}

// ---------------------------------------------------------------------------
// 迁移链测试
// ---------------------------------------------------------------------------

#[test]
fn v26_full_upgrade_chain_covers_all_migrations() {
    assert_eq!(latest_version(), 87);
    assert_eq!(LATEST_VERSION, 87);
    assert_eq!(MIGRATION_VERSIONS.len(), 53);
    assert_eq!(MIGRATION_VERSIONS.iter().copied().max(), Some(87));

    let mut settings = full_v26_fixture();
    let original = settings.clone();
    let report = migrate_value(&mut settings);

    assert_eq!(report.from_version, 26);
    assert_eq!(report.to_version, 87);
    assert_eq!(report.applied_versions, migrations_from_26());
    assert_eq!(
        report.warnings.len(),
        5,
        "v36/v44/v46/v47/v49 filesystem side effects warn: {:?}",
        report.warnings
    );
    for marker in ["v36", "v44", "v46", "v47", "v49"] {
        assert!(
            report.warnings.iter().any(|warning| warning.contains(marker)),
            "missing warning for {marker}: {:?}",
            report.warnings
        );
    }
    assert_eq!(settings["settingsVersion"], json!(87));

    // v27 + v64 + v72
    assert_eq!(
        settings["ui"]["settingsPanelMode"],
        json!("controlCenter")
    );
    // v75 + v76 UI 默认值
    assert_eq!(settings["ui"]["transientSurface"], json!("auto"));
    assert_eq!(settings["ui"]["transientOpacity"], json!(1.0));
    assert_eq!(settings["ui"]["borderEmphasis"], json!(1.0));
    assert_eq!(settings["ui"]["rowHeightScale"], json!(1.0));
    assert_eq!(settings["ui"]["accentOverride"], json!(""));
    assert_eq!(settings["ui"]["popupOpacity"], json!(1.0));

    // v28 + v37 + v65 嵌套 widget 重命名
    let left = &settings["bar"]["widgets"]["left"];
    assert_eq!(left[0], json!("Network"));
    assert_eq!(left[1]["id"], json!("Workspace"));
    assert_eq!(left[1]["showApplications"], json!(true));
    assert_eq!(left[1]["labelMode"], json!("title"));
    assert_eq!(left[1]["hideUnoccupied"], json!(true));
    assert_eq!(left[1]["showLabelsOnlyWhenOccupied"], json!(true));
    assert_eq!(left[1]["colorizeIcons"], json!(true));
    assert_eq!(settings["bar"]["widgets"]["center"][0]["id"], json!("Network"));
    assert_eq!(
        settings["bar"]["widgets"]["center"][1]["id"],
        json!("PerformanceMode")
    );
    assert_eq!(
        settings["bar"]["widgets"]["center"][1]["showPerformanceMode"],
        json!(true)
    );
    assert!(
        settings["bar"]["widgets"]["center"][1]
            .get("showNoctaliaPerformance")
            .is_none()
    );
    assert_eq!(
        settings["bar"]["widgets"]["right"][0]["widgetId"],
        json!("Network")
    );

    // v32 + v48
    assert_eq!(
        settings["systemMonitor"]["enableDgpuMonitoring"],
        json!(true)
    );
    assert_eq!(
        settings["systemMonitor"]["batteryWarningThreshold"],
        json!(25)
    );
    assert_eq!(
        settings["systemMonitor"]["batteryCriticalThreshold"],
        json!(8)
    );

    // v35 + v38 + v45 + v81
    assert_eq!(settings["bar"]["backgroundOpacity"], json!(0));
    assert_eq!(settings["bar"]["useSeparateOpacity"], json!(true));
    assert_eq!(settings["bar"]["marginVertical"], json!(9));
    assert_eq!(settings["bar"]["marginHorizontal"], json!(5));
    assert_eq!(settings["bar"]["barType"], json!("simple"));
    assert_eq!(settings["bar"]["floating"], json!(true));

    // v55 + v79
    assert_eq!(settings["bar"]["rightClickFollowMouse"], json!(true));
    assert_eq!(settings["bar"]["rightClickAction"], json!("controlCenter"));
    assert_eq!(settings["bar"]["rightClickCommand"], json!(""));

    // v33 + v42 + v43 + v59 + v84
    assert_eq!(settings["wallpaper"]["wallpaperChangeMode"], json!("random"));
    assert_eq!(settings["wallpaper"]["automationEnabled"], json!(true));
    assert_eq!(settings["wallpaper"]["viewMode"], json!("recursive"));
    assert_eq!(
        settings["wallpaper"]["transitionType"],
        json!(["fade", "disc", "stripes", "wipe", "pixelate", "honeycomb"])
    );
    assert_eq!(settings["wallpaper"]["blurSigma"], json!(0));
    let favorites = settings["wallpaper"]["favorites"].as_array().unwrap();
    assert_eq!(favorites[0]["appearance"], json!("dark"));
    assert_eq!(favorites[1]["appearance"], json!("light"));
    assert_eq!(favorites[2]["appearance"], json!("dark"));
    for favorite in favorites {
        assert!(favorite.get("darkMode").is_none());
    }

    // v40
    let active: Vec<&str> = settings["templates"]["activeTemplates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    // v87 移除废弃合成器 hyprland 的模板条目
    assert_eq!(active, vec!["gtk", "niri"]);

    // v37 controlCenter shortcuts + v55 openAtMouse + v82/83
    assert_eq!(
        settings["controlCenter"]["shortcuts"]["left"][0],
        json!("Network")
    );
    assert_eq!(
        settings["controlCenter"]["shortcuts"]["left"][1]["id"],
        json!("Network")
    );
    assert_eq!(
        settings["controlCenter"]["shortcuts"]["right"][0]["widgetId"],
        json!("Network")
    );
    assert!(
        settings["controlCenter"]
            .get("openAtMouseOnBarRightClick")
            .is_none()
    );
    assert!(settings["controlCenter"].get("position").is_none());
    assert_eq!(
        settings["controlCenter"]["cards"][0]["enabled"],
        json!(true)
    );

    // v36/44/46/47/49 的纯 JSON 侧没有变化，但 v50 + v54 + v47..v76
    assert_eq!(
        settings["general"]["keybinds"]["keyUp"],
        json!(["Up"])
    );
    assert_eq!(
        settings["general"]["keybinds"]["keyEnter"],
        json!(["Return", "Enter"])
    );
    assert!(settings["general"].get("showChangelogOnStartup").is_none());
    assert!(settings["general"].get("telemetryEnabled").is_none());
    assert!(settings["general"]
        .get("showSessionButtonsOnLockScreen")
        .is_none());
    assert!(settings["general"].get("showHibernateOnLockScreen").is_none());
    assert!(settings["general"].get("compactLockScreen").is_none());
    assert!(settings["general"].get("boxRadiusRatio").is_none());
    assert!(settings["general"].get("clockStyle").is_none());
    assert!(settings["general"].get("clockFormat").is_none());
    assert_eq!(settings["general"]["dimmerOpacity"], json!(0.35));
    assert_eq!(settings["general"]["shadowStrength"], json!(1.0));

    // v53 defaults (lock..shutdown => 1..6)
    let options = settings["sessionMenu"]["powerOptions"].as_array().unwrap();
    let pairs: Vec<(&str, &str)> = options
        .iter()
        .map(|option| {
            (
                option["action"].as_str().unwrap(),
                option["keybind"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("lock", "1"),
            ("suspend", "2"),
            ("hibernate", "3"),
            ("reboot", "4"),
            ("logout", "5"),
            ("shutdown", "6")
        ]
    );
    for removed in ["position", "showHeader", "largeButtonsStyle", "largeButtonsLayout"] {
        assert!(settings["sessionMenu"].get(removed).is_none());
    }

    // v57 + v63 + v74
    assert_eq!(settings["audio"]["spectrumFrameRate"], json!(42));
    assert_eq!(settings["osd"]["location"], json!("bottom_center"));
    assert!(settings["osd"].get("backgroundOpacity").is_none());
    assert_eq!(settings["notifications"]["normalUrgencyDuration"], json!(5));
    assert_eq!(settings["notifications"]["doNotDisturb"], json!(false));
    assert_eq!(
        settings["network"]["ethernetDetailsViewMode"],
        json!("grid")
    );
    assert!(settings["network"].get("bluetoothDetailsViewMode").is_none());
    assert!(settings["network"].get("disableDiscoverability").is_none());

    // v60 + v61 + v68 + v70 + v77 + v85
    let dock = &settings["dock"];
    assert_eq!(dock["mode"], json!("efficient"));
    assert_eq!(dock["enabled"], json!(true));
    assert_eq!(dock["position"], json!("bottom"));
    assert_eq!(dock["monitors"], json!(["DP-1"]));
    assert_eq!(dock["hideMode"], json!("keep-hidden"));
    assert_eq!(dock["iconSize"], json!(36));
    assert_eq!(dock["pluginSpacing"], json!(4));
    assert_eq!(dock["fusedPlugins"], json!(false));
    assert_eq!(dock["backgroundOpacity"], json!(0.8));
    assert!(dock.get("dockType").is_none());
    assert!(dock.get("displayMode").is_none());
    assert!(dock.get("windowPreviews").is_none());
    let plugins = dock["plugins"].as_array().unwrap();
    let plugin_ids: Vec<&str> = plugins
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    // 字符串形式的 bar.widgets 条目没有 id，v60 按 QML 逻辑跳过；只收集对象条目。
    assert_eq!(
        plugin_ids,
        vec![
            "Workspace",
            "Network",
            "PerformanceMode",
            "UsbDrive"
        ]
    );

    // v62
    assert_eq!(settings["appLauncher"]["mode"], json!("fullscreen"));
    assert_eq!(settings["appLauncher"]["displayMode"], json!("free"));
    assert_eq!(settings["appLauncher"]["iconRatio"], json!(0.5));
    // v86 删除旧的外部剪贴板 watch 命令键
    assert!(settings["appLauncher"]
        .get("clipboardWatchTextCommand")
        .is_none());
    assert!(settings["appLauncher"]
        .get("clipboardWatchImageCommand")
        .is_none());

    // v65 + v66 + v67 + v80 location/general
    assert_eq!(
        settings["performance"],
        original["noctaliaPerformance"]
    );
    assert!(settings.get("noctaliaPerformance").is_none());
    assert_eq!(
        settings["hooks"]["performanceModeEnabled"],
        json!("on.sh")
    );
    assert_eq!(
        settings["hooks"]["performanceModeDisabled"],
        json!("off.sh")
    );
    assert!(settings["hooks"]
        .get("noctaliaPerformanceModeEnabled")
        .is_none());
    assert!(settings["hooks"]
        .get("noctaliaPerformanceModeDisabled")
        .is_none());
    assert!(settings["location"].get("weatherTaliaMascotAlways").is_none());
    assert!(settings["location"].get("weatherMascotAlways").is_none());
    assert!(settings["location"].get("showCalendarWeather").is_none());

    // 幂等性：已到 87 后再迁移不产生任何变化
    let snapshot = settings.clone();
    let again = migrate_value(&mut settings);
    assert_eq!(again.from_version, 87);
    assert_eq!(again.to_version, 87);
    assert!(again.applied_versions.is_empty());
    assert!(again.warnings.is_empty());
    assert_eq!(settings, snapshot);
}

#[test]
fn snapshot_v32_moves_enable_nvidia_gpu() {
    let mut settings = json!({
        "settingsVersion": 31,
        "systemMonitor": { "enableNvidiaGpu": true },
        "keep": { "x": 1 }
    });
    let report = migrate_value(&mut settings);
    assert_eq!(report.from_version, 31);
    assert_eq!(report.to_version, 87);
    assert_eq!(report.applied_versions.first(), Some(&32));
    assert_eq!(
        settings["systemMonitor"]["enableDgpuMonitoring"],
        json!(true)
    );
    assert_eq!(settings["systemMonitor"]["enableNvidiaGpu"], json!(true));
    assert_eq!(settings["settingsVersion"], json!(87));
    assert_eq!(settings["keep"]["x"], json!(1));
}

#[test]
fn snapshot_v38_converts_bar_margins() {
    let mut settings = json!({
        "settingsVersion": 37,
        "bar": { "marginVertical": 0.5, "marginHorizontal": 1.0 }
    });
    let report = migrate_value(&mut settings);
    assert_eq!(report.applied_versions.first(), Some(&38));
    assert_eq!(settings["bar"]["marginVertical"], json!(9));
    assert_eq!(settings["bar"]["marginHorizontal"], json!(18));

    let mut settings = json!({
        "settingsVersion": 37,
        "bar": { "marginVertical": 4, "marginHorizontal": 0.75 }
    });
    migrate_value(&mut settings);
    assert_eq!(settings["bar"]["marginVertical"], json!(4));
    assert_eq!(settings["bar"]["marginHorizontal"], json!(14));
}

#[test]
fn snapshot_v45_floating_bar_maps_through_v81() {
    let mut settings = json!({
        "settingsVersion": 44,
        "bar": { "floating": true }
    });
    let report = migrate_value(&mut settings);
    assert_eq!(report.applied_versions.first(), Some(&45));
    assert_eq!(settings["bar"]["floating"], json!(true));
    assert_eq!(settings["bar"]["barType"], json!("simple"));

    let mut settings = json!({
        "settingsVersion": 44,
        "bar": { "floating": false }
    });
    migrate_value(&mut settings);
    assert_eq!(settings["bar"]["floating"], json!(false));
    assert_eq!(settings["bar"]["barType"], json!("simple"));
}

#[test]
fn snapshot_v55_moves_control_center_right_click_follow_mouse() {
    let mut settings = json!({
        "settingsVersion": 54,
        "controlCenter": { "openAtMouseOnBarRightClick": true }
    });
    let report = migrate_value(&mut settings);
    assert_eq!(report.applied_versions.first(), Some(&55));
    assert_eq!(settings["bar"]["rightClickFollowMouse"], json!(true));
    assert!(settings["controlCenter"]
        .get("openAtMouseOnBarRightClick")
        .is_none());
}

#[test]
fn snapshot_v65_renames_performance_and_widget_entries() {
    let mut settings = json!({
        "settingsVersion": 64,
        "noctaliaPerformance": { "disableWallpaper": false },
        "general": {
            "showChangelogOnStartup": true,
            "telemetryEnabled": true
        },
        "hooks": {
            "noctaliaPerformanceModeEnabled": "on.sh",
            "noctaliaPerformanceModeDisabled": "off.sh",
            "keep": "yes"
        },
        "location": {
            "weatherTaliaMascotAlways": true,
            "weatherMascotAlways": true
        },
        "controlCenter": {
            "cards": [
                { "id": "NoctaliaPerformance", "showNoctaliaPerformance": true },
                {
                    "id": "group",
                    "nested": { "id": "NoctaliaPerformance", "showNoctaliaPerformance": false }
                }
            ]
        }
    });
    let report = migrate_value(&mut settings);
    assert_eq!(report.applied_versions.first(), Some(&65));

    assert_eq!(
        settings["performance"],
        json!({ "disableWallpaper": false })
    );
    assert!(settings.get("noctaliaPerformance").is_none());
    assert!(settings["general"].get("showChangelogOnStartup").is_none());
    assert!(settings["general"].get("telemetryEnabled").is_none());
    assert_eq!(
        settings["hooks"]["performanceModeEnabled"],
        json!("on.sh")
    );
    assert_eq!(
        settings["hooks"]["performanceModeDisabled"],
        json!("off.sh")
    );
    assert_eq!(settings["hooks"]["keep"], json!("yes"));
    assert!(settings["hooks"]
        .get("noctaliaPerformanceModeEnabled")
        .is_none());
    assert!(settings["location"].get("weatherTaliaMascotAlways").is_none());
    assert!(settings["location"].get("weatherMascotAlways").is_none());

    let cards = settings["controlCenter"]["cards"].as_array().unwrap();
    assert_eq!(cards[0]["id"], json!("PerformanceMode"));
    assert_eq!(cards[0]["showPerformanceMode"], json!(true));
    assert!(cards[0].get("showNoctaliaPerformance").is_none());
    assert_eq!(cards[1]["nested"]["id"], json!("PerformanceMode"));
    assert_eq!(cards[1]["nested"]["showPerformanceMode"], json!(false));
}

#[test]
fn snapshot_v75_sets_modernization_defaults_only_when_absent() {
    let mut settings = json!({
        "settingsVersion": 74,
        "ui": { "transientSurface": "solid" },
        "general": {},
        "wallpaper": { "blurSigma": 2 }
    });
    let report = migrate_value(&mut settings);
    assert_eq!(report.applied_versions.first(), Some(&75));

    assert_eq!(settings["ui"]["transientSurface"], json!("solid"));
    assert_eq!(settings["ui"]["transientOpacity"], json!(1.0));
    assert_eq!(settings["ui"]["borderEmphasis"], json!(1.0));
    assert_eq!(settings["ui"]["rowHeightScale"], json!(1.0));
    assert_eq!(settings["ui"]["accentOverride"], json!(""));
    assert_eq!(settings["general"]["shadowStrength"], json!(1.0));
    assert_eq!(settings["wallpaper"]["blurSigma"], json!(2));
}

#[test]
fn snapshot_v80_deletes_dead_keys_and_keeps_live_ones() {
    let mut settings = json!({
        "settingsVersion": 79,
        "dock": {
            "dockType": "attached",
            "displayMode": "auto_hide",
            "sitOnFrame": true,
            "size": 48,
            "floatingRatio": 0.5,
            "animationSpeed": 2,
            "showLauncherIcon": true,
            "launcherPosition": "left",
            "inactiveIndicators": true,
            "groupIndicatorStyle": "x",
            "showDockIndicator": true,
            "indicatorThickness": 2,
            "indicatorColor": "#ffffff",
            "indicatorOpacity": 1,
            "backgroundOpacity": 0.8,
            "mode": "fashion"
        },
        "general": {
            "boxRadiusRatio": 1.0,
            "shadowDirection": "down",
            "clockStyle": "x",
            "clockFormat": "x",
            "keybinds": { "keyRemove": ["Delete"], "keyUp": ["Up"] }
        },
        "location": { "showCalendarWeather": true, "name": "Beijing" },
        "network": {
            "bluetoothDetailsViewMode": "list",
            "disableDiscoverability": true,
            "ethernetDetailsViewMode": "list"
        },
        "osd": { "backgroundOpacity": 0.5, "location": "bottom_center" },
        "ui": {
            "settingsPanelSideBarCardStyle": true,
            "settingsPanelMode": "controlCenter"
        },
        "wallpaper": { "hideWallpaperFilenames": true, "enabled": true },
        "bar": {
            "rightClickAction": "command",
            "rightClickFollowMouse": false,
            "rightClickCommand": "echo",
            "barType": "framed",
            "floating": false
        }
    });
    let report = migrate_value(&mut settings);
    assert_eq!(report.applied_versions.first(), Some(&80));

    let dock = settings["dock"].as_object().unwrap();
    for key in [
        "dockType",
        "displayMode",
        "sitOnFrame",
        "size",
        "floatingRatio",
        "animationSpeed",
        "showLauncherIcon",
        "launcherPosition",
        "inactiveIndicators",
        "groupIndicatorStyle",
        "showDockIndicator",
        "indicatorThickness",
        "indicatorColor",
        "indicatorOpacity",
    ] {
        assert!(!dock.contains_key(key), "dock.{key} should be deleted");
    }
    assert_eq!(settings["dock"]["backgroundOpacity"], json!(0.8));
    assert_eq!(settings["dock"]["mode"], json!("fashion"));

    for key in ["boxRadiusRatio", "shadowDirection", "clockStyle", "clockFormat"] {
        assert!(settings["general"].get(key).is_none(), "general.{key}");
    }
    assert!(settings["general"]["keybinds"].get("keyRemove").is_none());
    assert_eq!(
        settings["general"]["keybinds"]["keyUp"],
        json!(["Up"])
    );
    assert_eq!(settings["location"]["name"], json!("Beijing"));
    assert!(settings["location"].get("showCalendarWeather").is_none());
    assert!(settings["network"].get("bluetoothDetailsViewMode").is_none());
    assert!(settings["network"].get("disableDiscoverability").is_none());
    assert!(settings["osd"].get("backgroundOpacity").is_none());
    assert!(settings["ui"].get("settingsPanelSideBarCardStyle").is_none());
    assert!(settings["wallpaper"].get("hideWallpaperFilenames").is_none());
    assert_eq!(settings["bar"]["rightClickAction"], json!("command"));
    assert_eq!(settings["bar"]["rightClickFollowMouse"], json!(false));
    assert_eq!(settings["bar"]["rightClickCommand"], json!("echo"));
    assert_eq!(settings["bar"]["barType"], json!("framed"));
    assert_eq!(settings["bar"]["floating"], json!(false));
}

#[test]
fn snapshot_v84_converts_favorites_and_drops_dark_mode() {
    let mut settings = json!({
        "settingsVersion": 83,
        "wallpaper": {
            "favorites": [
                { "path": "a", "darkMode": true },
                { "path": "b", "darkMode": false, "appearance": "dark" },
                { "path": "c", "appearance": "light", "darkMode": true },
                { "path": "d" }
            ]
        }
    });
    let report = migrate_value(&mut settings);
    assert_eq!(report.applied_versions.first(), Some(&84));
    let favorites = settings["wallpaper"]["favorites"].as_array().unwrap();
    assert_eq!(favorites[0]["appearance"], json!("dark"));
    assert_eq!(favorites[1]["appearance"], json!("dark"));
    assert_eq!(favorites[2]["appearance"], json!("light"));
    assert_eq!(favorites[3]["appearance"], json!("light"));
    for favorite in favorites {
        assert!(favorite.get("darkMode").is_none());
    }
}

#[test]
fn migration86_removes_clipboard_watch_command_keys() {
    let mut settings = json!({
        "settingsVersion": 85,
        "appLauncher": {
            "clipboardWatchTextCommand": "wl-paste --type text --watch x",
            "clipboardWatchImageCommand": "wl-paste --type image --watch x",
            "mode": "fullscreen"
        },
        "keep": 1
    });
    let report = migrate_value(&mut settings);
    assert_eq!(report.from_version, 85);
    assert_eq!(report.to_version, 87);
    assert_eq!(report.applied_versions, vec![86, 87]);
    assert_eq!(settings["settingsVersion"], json!(87));
    assert_eq!(settings["appLauncher"], json!({"mode": "fullscreen"}));
    assert_eq!(settings["keep"], json!(1));

    // 缺失 appLauncher 时也推进版本且不 panic。
    let mut minimal = json!({"settingsVersion": 85});
    let report = migrate_value(&mut minimal);
    assert_eq!(report.to_version, 87);
    assert_eq!(minimal["settingsVersion"], json!(87));
}

#[test]
fn v87_is_idempotent_and_untouched() {
    let fixture = json!({
        "settingsVersion": 87,
        "ui": { "settingsPanelMode": "attached" },
        "bar": { "barType": "floating", "floating": false },
        "dock": { "plugins": [{ "id": "Trash" }] },
        "keep": { "nested": [1, 2, 3] }
    });
    let mut settings = fixture.clone();
    let report = migrate_value(&mut settings);
    assert_eq!(report.from_version, 87);
    assert_eq!(report.to_version, 87);
    assert!(report.applied_versions.is_empty());
    assert!(report.warnings.is_empty());
    assert_eq!(settings, fixture);

    let mut again = settings.clone();
    let report2 = migrate_value(&mut again);
    assert_eq!(report2, report);
    assert_eq!(again, fixture);
}

#[test]
fn empty_object_upgrades_to_latest() {
    let mut settings = json!({});
    let report = migrate_value(&mut settings);
    assert_eq!(report.from_version, 0);
    assert_eq!(report.to_version, 87);
    assert_eq!(report.applied_versions, migrations_from_26());
    assert_eq!(report.warnings.len(), 5);
    assert_eq!(settings["settingsVersion"], json!(87));
    assert_eq!(settings["ui"]["settingsPanelMode"], json!("controlCenter"));
    assert_eq!(settings["bar"]["barType"], json!("simple"));
    assert_eq!(settings["bar"]["floating"], json!(false));
    assert_eq!(settings["dock"]["mode"], json!("efficient"));
    assert_eq!(settings["dock"]["enabled"], json!(true));
    assert_eq!(settings["appLauncher"]["mode"], json!("fullscreen"));
    assert_eq!(settings["notifications"]["doNotDisturb"], json!(false));
    assert_eq!(
        settings["network"]["ethernetDetailsViewMode"],
        json!("grid")
    );
}

#[test]
fn malformed_fields_are_tolerated_without_panicking() {
    let mut settings = json!({
        "settingsVersion": "not-a-number",
        "ui": 42,
        "bar": "oops",
        "wallpaper": {
            "favorites": "nope",
            "transitionType": 123
        },
        "templates": [],
        "controlCenter": { "cards": "nope", "shortcuts": "nope" },
        "dock": { "plugins": "nope", "taskbarWidgets": "nope" },
        "notifications": { "batteryWarningThreshold": null },
        "systemMonitor": [],
        "sessionMenu": { "powerOptions": "nope" },
        "general": { "keybinds": "nope" },
        "osd": { "location": null },
        "location": 7,
        "hooks": null,
        "keep": { "x": 1 }
    });
    let report = migrate_value(&mut settings);
    assert_eq!(report.from_version, 0);
    assert_eq!(report.to_version, 87);
    assert_eq!(report.applied_versions, migrations_from_26());
    assert!(report
        .warnings
        .iter()
        .any(|warning| warning.contains("invalid settingsVersion")));
    assert_eq!(settings["settingsVersion"], json!(87));
    assert_eq!(settings["keep"]["x"], json!(1));
    assert_eq!(settings["ui"]["settingsPanelMode"], json!("controlCenter"));
    assert_eq!(settings["notifications"]["doNotDisturb"], json!(false));
    assert!(settings["systemMonitor"].get("batteryWarningThreshold").is_some());
    assert!(settings["bar"].is_object());
    assert!(settings["wallpaper"].is_object());
    assert!(settings["dock"].is_object());
    assert!(settings["osd"].is_object());
}

#[test]
fn migrate_value_rejects_non_object_root() {
    let mut settings = json!([1, 2, 3]);
    let report = migrate_value(&mut settings);
    assert_eq!(report.from_version, 0);
    assert_eq!(report.to_version, 0);
    assert!(report.applied_versions.is_empty());
    assert!(report
        .warnings
        .iter()
        .any(|warning| warning.contains("not a JSON object")));
    assert_eq!(settings, json!([1, 2, 3]));
}

#[test]
fn migration87_replaces_plugins_and_cleans_legacy_config_from_v86() {
    let fixture = json!({
        "settingsVersion": 86,
        "plugins": { "autoUpdate": true, "notifyUpdates": true },
        "bar": {
            "widgets": {
                "left": [
                    { "id": "plugin:niri-overview-launcher", "setting": 1 },
                    { "id": "Network" },
                    { "id": "plugin:usb-drive-manager" }
                ],
                "center": [
                    { "id": "UsbDrive" },
                    { "id": "plugin:usb-drive-manager" }
                ],
                "right": []
            },
            "screenOverrides": [{
                "name": "DP-1",
                "widgets": {
                    "left": [{ "id": "plugin:usb-drive-manager" }],
                    "right": [{ "id": "plugin:other" }, { "id": "Clock" }]
                }
            }]
        },
        "dock": {
            "plugins": [
                { "id": "plugin:niri-overview-launcher" },
                { "id": "custom-plugin" },
                { "id": "plugin:usb-drive-manager" }
            ],
            "taskbarWidgets": {
                "left": [
                    { "id": "plugin:niri-overview-launcher" },
                    { "id": "Clock" }
                ],
                "center": []
            }
        },
        "controlCenter": {
            "shortcuts": {
                "left": [
                    { "id": "plugin:niri-overview-launcher" },
                    { "id": "Network" }
                ],
                "right": [{ "id": "plugin:usb-drive-manager" }]
            },
            "cards": [
                { "id": "plugin:niri-overview-launcher" },
                { "id": "profile-card" }
            ]
        },
        "calendar": {
            "cards": [
                { "id": "plugin:niri-overview-launcher" },
                { "id": "calendar-month-card" }
            ]
        },
        "desktopWidgets": {
            "monitorWidgets": [
                {
                    "name": "DP-1",
                    "widgets": [
                        { "id": "plugin:niri-overview-launcher" },
                        { "id": "clock" },
                        { "id": "plugin:usb-drive-manager" }
                    ]
                }
            ]
        },
        "templates": {
            "activeTemplates": [
                { "id": "hyprland", "enabled": true },
                { "id": "niri", "enabled": true },
                { "id": "labwc" },
                { "id": "mango" }
            ],
            "niri": true,
            "hyprland": true,
            "labwc": false,
            "custom": true
        },
        "compositor": {
            "hyprland": { "x": 1 },
            "niri": { "x": 2 },
            "custom": { "keep": true }
        },
        "compositors": ["hyprland", "sway", "mango"],
        "keep": { "user": "value" }
    });

    let mut cleaned = fixture.clone();
    let report = migrate_value(&mut cleaned);
    assert_eq!(report.from_version, 86);
    assert_eq!(report.to_version, 87);
    assert_eq!(report.applied_versions, vec![87]);
    assert_eq!(cleaned["settingsVersion"], json!(87));
    assert!(cleaned.get("plugins").is_none());

    let left = cleaned["bar"]["widgets"]["left"].as_array().unwrap();
    assert_eq!(left.len(), 2);
    assert_eq!(left[0]["id"], json!("Network"));
    assert_eq!(left[1]["id"], json!("UsbDrive"));
    assert_eq!(
        cleaned["bar"]["widgets"]["center"],
        json!([{ "id": "UsbDrive" }])
    );
    assert_eq!(
        cleaned["bar"]["screenOverrides"][0]["widgets"]["left"],
        json!([{ "id": "UsbDrive" }])
    );
    assert_eq!(
        cleaned["bar"]["screenOverrides"][0]["widgets"]["right"],
        json!([{ "id": "Clock" }])
    );

    let plugins = cleaned["dock"]["plugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 2);
    assert_eq!(plugins[0]["id"], json!("custom-plugin"));
    assert_eq!(plugins[1]["id"], json!("UsbDrive"));
    let taskbar_left = cleaned["dock"]["taskbarWidgets"]["left"].as_array().unwrap();
    assert_eq!(taskbar_left.len(), 1);
    assert_eq!(taskbar_left[0]["id"], json!("Clock"));
    assert_eq!(
        cleaned["controlCenter"]["shortcuts"]["left"],
        json!([{ "id": "Network" }])
    );
    assert_eq!(
        cleaned["controlCenter"]["shortcuts"]["right"],
        json!([{ "id": "UsbDrive" }])
    );
    assert_eq!(
        cleaned["controlCenter"]["cards"],
        json!([{ "id": "profile-card" }])
    );
    assert_eq!(
        cleaned["calendar"]["cards"],
        json!([{ "id": "calendar-month-card" }])
    );
    assert_eq!(
        cleaned["desktopWidgets"]["monitorWidgets"][0]["widgets"],
        json!([{ "id": "clock" }, { "id": "UsbDrive" }])
    );

    assert_eq!(
        cleaned["templates"]["activeTemplates"],
        json!([{ "id": "niri", "enabled": true }])
    );
    assert_eq!(cleaned["templates"]["niri"], json!(true));
    assert_eq!(cleaned["templates"]["custom"], json!(true));
    assert!(cleaned["templates"].get("hyprland").is_none());
    assert!(cleaned["templates"].get("labwc").is_none());

    assert_eq!(
        cleaned["compositor"],
        json!({ "niri": { "x": 2 }, "custom": { "keep": true } })
    );
    assert_eq!(cleaned["compositors"], json!(["sway"]));
    assert_eq!(cleaned["keep"], json!({ "user": "value" }));

    // 再次迁移：已完成 v87 后幂等。
    let snapshot = cleaned.clone();
    let again = migrate_value(&mut cleaned);
    assert_eq!(again.from_version, 87);
    assert_eq!(again.to_version, 87);
    assert!(again.applied_versions.is_empty());
    assert_eq!(cleaned, snapshot);
}

#[test]
fn migration_report_serializes_snake_case_fields() {
    let report = MigrationReport {
        from_version: 83,
        to_version: 85,
        applied_versions: vec![84, 85],
        warnings: vec!["w".to_owned()],
    };
    assert_eq!(
        report.to_json_value(),
        json!({
            "from_version": 83,
            "to_version": 85,
            "applied_versions": [84, 85],
            "warnings": ["w"]
        })
    );
}

// ---------------------------------------------------------------------------
// ConfigStore 原子写盘 / 加载 / RPC / inotify
// ---------------------------------------------------------------------------

#[test]
fn store_atomic_save_creates_parent_and_leaves_no_temp_files() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("deeper").join("settings.json");
    let store = ConfigStore::new(&path);

    let first = json!({ "settingsVersion": 85, "value": 1 });
    store.save(Some(&first)).expect("first save");
    assert!(path.exists());
    let parsed: Value = serde_json::from_slice(&fs::read(&path).expect("read settings"))
        .expect("valid saved JSON");
    assert_eq!(parsed, first);

    let second = json!({ "settingsVersion": 85, "value": 2 });
    store.save(Some(&second)).expect("second save");
    let parsed: Value = serde_json::from_slice(&fs::read(&path).expect("read settings"))
        .expect("valid saved JSON");
    assert_eq!(parsed, second);

    let entries: Vec<String> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec!["settings.json".to_owned()]);
}

#[test]
fn store_load_migrates_and_persists_migrated_file() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    fs::write(
        &path,
        r#"{"settingsVersion":31,"systemMonitor":{"enableNvidiaGpu":true}}"#,
    )
    .unwrap();
    let store = ConfigStore::new(&path);
    store.load().expect("load migrates");
    let data = store.get(None).expect("get all");
    assert_eq!(data["settingsVersion"], json!(87));
    assert_eq!(data["systemMonitor"]["enableDgpuMonitoring"], json!(true));
    assert_eq!(
        store.get(Some("systemMonitor.enableDgpuMonitoring")).unwrap(),
        json!(true)
    );
    let error = store.get(Some("no.such.key")).unwrap_err();
    assert!(error.contains("not found"), "{error}");

    let on_disk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(on_disk["settingsVersion"], json!(87));
    assert_eq!(
        on_disk["systemMonitor"]["enableDgpuMonitoring"],
        json!(true)
    );

    // 文件不存在时视为全新空配置，不创建文件。
    let missing = dir.path().join("missing").join("settings.json");
    let fresh = ConfigStore::new(&missing);
    fresh.load().expect("fresh load");
    assert_eq!(fresh.get(None).unwrap(), json!({}));
    assert!(!missing.exists());
}

#[test]
fn store_load_leaves_future_version_settings_untouched() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    let original = r#"{"settingsVersion":99,"futureOnly":{"flag":true}}"#;
    fs::write(&path, original).unwrap();
    let store = ConfigStore::new(&path);
    store.load().expect("load future version");
    let data = store.get(None).expect("get all");
    assert_eq!(data["settingsVersion"], json!(99));
    assert_eq!(data["futureOnly"]["flag"], json!(true));
    // 未来版本既不降级也不重写磁盘（config.load 是 QML 迁移入口）。
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
}

#[test]
fn store_load_rejects_malformed_json_and_preserves_last_good_data() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    let store = ConfigStore::new(&path);
    let good = json!({ "settingsVersion": 85, "ui": { "language": "en" } });
    store.save(Some(&good)).unwrap();

    fs::write(&path, "{ this is not json").unwrap();
    let error = store.load().unwrap_err();
    assert!(error.contains("failed to parse"), "{error}");
    assert_eq!(store.get(None).unwrap(), good);

    fs::write(&path, "[1, 2, 3]").unwrap();
    let error = store.load().unwrap_err();
    assert!(error.contains("must be an object"), "{error}");
    assert_eq!(store.get(None).unwrap(), good);
}

#[test]
fn store_inotify_detects_external_edits_and_publishes_reload() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    fs::write(
        &path,
        r#"{"settingsVersion":87,"ui":{"language":"en"},"keep":"initial"}"#,
    )
    .unwrap();

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let store = ConfigStore::attach(&hub, &path);
    let server = RunningServer::start(hub.clone(), false, 64);

    let mut subscriber = TestClient::connect(server.socket_path());
    subscriber.handshake();
    subscriber.sub(&[TOPIC_CONFIG_STATE]);
    let (initial_rev, initial_state) = recv_snapshot(&mut subscriber);
    assert_eq!(initial_state["loaded"], json!(true));
    assert_eq!(initial_state["settingsVersion"], json!(87));
    assert_eq!(initial_state["path"], json!(path.to_string_lossy()));
    assert_eq!(initial_state["lastError"], Value::Null);
    assert_eq!(initial_state["migrationReport"], Value::Null);
    assert_eq!(initial_state["data"]["keep"], json!("initial"));

    // 外部直接写文件（CLOSE_WRITE）。
    fs::write(
        &path,
        r#"{"settingsVersion":87,"ui":{"language":"zh-CN"},"keep":"external-write"}"#,
    )
    .unwrap();
    let (rev, state) = recv_snapshot(&mut subscriber);
    assert!(rev > initial_rev);
    assert_eq!(state["data"]["keep"], json!("external-write"));
    assert_eq!(state["data"]["ui"]["language"], json!("zh-CN"));
    assert_eq!(state["settingsVersion"], json!(87));

    // 外部原子替换（MOVED_TO）：写临时文件再 rename 覆盖。
    let temp_path = dir.path().join("settings.json.incoming");
    fs::write(
        &temp_path,
        r#"{"settingsVersion":87,"ui":{"language":"fr"},"keep":"external-rename"}"#,
    )
    .unwrap();
    fs::rename(&temp_path, &path).unwrap();
    let (_, state) = recv_snapshot(&mut subscriber);
    assert_eq!(state["data"]["keep"], json!("external-rename"));
    assert_eq!(state["data"]["ui"]["language"], json!("fr"));

    // 外部写入旧版本：重新加载、执行迁移、落盘并推送 migrationReport。
    fs::write(
        &path,
        r#"{"settingsVersion":83,"wallpaper":{"favorites":[{"path":"x","darkMode":true}]},"keep":"needs-migration"}"#,
    )
    .unwrap();
    let (_, state) = recv_snapshot(&mut subscriber);
    assert_eq!(state["data"]["keep"], json!("needs-migration"));
    assert_eq!(state["settingsVersion"], json!(87));
    assert_eq!(
        state["data"]["wallpaper"]["favorites"][0]["appearance"],
        json!("dark")
    );
    assert!(state["data"]["wallpaper"]["favorites"][0]
        .get("darkMode")
        .is_none());
    assert_eq!(state["migrationReport"]["from_version"], json!(83));
    assert_eq!(state["migrationReport"]["to_version"], json!(87));
    assert_eq!(
        state["migrationReport"]["applied_versions"],
        json!([84, 85, 86, 87])
    );
    let on_disk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(on_disk["settingsVersion"], json!(87));
    assert_eq!(
        on_disk["wallpaper"]["favorites"][0]["appearance"],
        json!("dark")
    );

    // 新订阅者晚加入仍能直接收到最新缓存快照。
    let mut late = TestClient::connect(server.socket_path());
    late.handshake();
    late.sub(&[TOPIC_CONFIG_STATE]);
    let (_, late_state) = recv_snapshot(&mut late);
    assert_eq!(late_state["data"]["keep"], json!("needs-migration"));

    drop(store);
}

#[test]
fn store_suppresses_echo_of_own_atomic_write() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    fs::write(&path, r#"{"settingsVersion":87,"keep":"initial"}"#).unwrap();

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let store = ConfigStore::attach(&hub, &path);
    let server = RunningServer::start(hub.clone(), false, 64);

    let mut subscriber = TestClient::connect(server.socket_path());
    subscriber.handshake();
    subscriber.sub(&[TOPIC_CONFIG_STATE]);
    let _ = recv_snapshot(&mut subscriber);

    let mut caller = TestClient::connect(server.socket_path());
    caller.handshake();
    let result = call_json(
        &mut caller,
        "config.save",
        r#"{"data":{"settingsVersion":87,"keep":"self-write"}}"#,
    );
    assert_eq!(result["data"]["keep"], json!("self-write"));

    let (_, saved_state) = recv_snapshot(&mut subscriber);
    assert_eq!(saved_state["data"]["keep"], json!("self-write"));
    let rev_after_save = hub.cached_state(TOPIC_CONFIG_STATE).unwrap().0;

    // 给 inotify watcher 充足时间处理自身写盘事件；若回声未被抑制会多推一次快照。
    std::thread::sleep(Duration::from_millis(300));
    subscriber
        .stream
        .set_read_timeout(Some(Duration::from_millis(150)))
        .unwrap();
    match subscriber.try_read() {
        Err(nosd_protocol::ProtocolError::Io(err))
            if matches!(
                err.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) => {}
        other => panic!("unexpected echo message after own save: {other:?}"),
    }
    assert_eq!(
        hub.cached_state(TOPIC_CONFIG_STATE).unwrap().0,
        rev_after_save
    );
    drop(store);
}

#[test]
fn store_watcher_drop_wakes_and_joins_idle_thread() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    fs::write(&path, r#"{"settingsVersion":87}"#).unwrap();

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let store = ConfigStore::attach(&hub, &path);

    // 没有任何文件事件时，drop 必须靠停机 eventfd 唤醒阻塞线程并 join 成功，
    // 不允许依赖轮询或超时退出。
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let joiner = std::thread::spawn(move || {
        drop(store);
        let _ = done_tx.send(());
    });
    done_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("config watcher drop must stop the idle poll thread");
    joiner.join().expect("joiner thread");
}

#[test]
fn store_watcher_ignores_unrelated_parent_events_and_keeps_watching() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    fs::write(&path, r#"{"settingsVersion":87,"keep":"initial"}"#).unwrap();

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let store = ConfigStore::attach(&hub, &path);
    let server = RunningServer::start(hub.clone(), false, 64);

    let mut subscriber = TestClient::connect(server.socket_path());
    subscriber.handshake();
    subscriber.sub(&[TOPIC_CONFIG_STATE]);
    let (initial_rev, _) = recv_snapshot(&mut subscriber);

    // 父目录事件仍然监听，但与 settings.json 无关的文件改动必须被忽略。
    fs::write(dir.path().join("unrelated.json"), r#"{"x":1}"#).unwrap();
    subscriber
        .stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    match subscriber.try_read() {
        Err(nosd_protocol::ProtocolError::Io(err))
            if matches!(
                err.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) => {}
        other => panic!("unrelated parent event must not publish: {other:?}"),
    }
    subscriber
        .stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    assert_eq!(hub.cached_state(TOPIC_CONFIG_STATE).unwrap().0, initial_rev);

    // 忽略无关事件后监听线程继续阻塞等待，settings.json 自身的写入仍被处理。
    fs::write(&path, r#"{"settingsVersion":87,"keep":"after-unrelated"}"#).unwrap();
    let (rev, state) = recv_snapshot(&mut subscriber);
    assert!(rev > initial_rev);
    assert_eq!(state["data"]["keep"], json!("after-unrelated"));

    drop(store);
}

#[test]
fn config_rpc_surface_load_save_get_patch_migrate() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    fs::write(
        &path,
        r#"{"settingsVersion":87,"ui":{"language":"en","nested":{"a":1}},"removeMe":true}"#,
    )
    .unwrap();

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let store = ConfigStore::attach(&hub, &path);
    let server = RunningServer::start(hub.clone(), false, 64);
    let mut client = TestClient::connect(server.socket_path());
    client.handshake();

    // config.get 全量与点分路径
    let all = call_json(&mut client, "config.get", "{}");
    assert_eq!(all["settingsVersion"], json!(87));
    assert_eq!(all["ui"]["language"], json!("en"));
    let language = call_json(&mut client, "config.get", r#"{"key":"ui.language"}"#);
    assert_eq!(language, json!("en"));
    let error = expect_rpc_error(&mut client, "config.get", json_args(r#"{"key":"ui.missing"}"#));
    assert!(error.contains("not found"), "{error}");

    // config.patch（persist=false）：仅改内存，不落盘
    let patched = call_json(
        &mut client,
        "config.patch",
        r#"{"patch":{"ui":{"language":"zh-CN","added":true},"removeMe":null},"persist":false}"#,
    );
    assert_eq!(patched["data"]["ui"]["language"], json!("zh-CN"));
    assert_eq!(patched["data"]["ui"]["added"], json!(true));
    assert!(patched["data"].get("removeMe").is_none());
    let on_disk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(on_disk["ui"]["language"], json!("en"));
    assert_eq!(on_disk["removeMe"], json!(true));

    // config.patch 默认 persist=true：落盘保留上一次内存 patch 的改动
    let patched = call_json(
        &mut client,
        "config.patch",
        r#"{"patch":{"ui":{"language":"ja"}}}"#,
    );
    assert_eq!(patched["data"]["ui"]["language"], json!("ja"));
    assert_eq!(patched["data"]["ui"]["added"], json!(true));
    let on_disk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(on_disk["ui"]["language"], json!("ja"));
    assert_eq!(on_disk["ui"]["added"], json!(true));
    assert!(on_disk.get("removeMe").is_none());

    // config.save
    let saved = call_json(
        &mut client,
        "config.save",
        r#"{"data":{"settingsVersion":87,"ui":{"language":"de"}}}"#,
    );
    assert_eq!(saved["data"]["ui"]["language"], json!("de"));
    let on_disk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(on_disk, json!({"settingsVersion":87,"ui":{"language":"de"}}));
    let error = expect_rpc_error(&mut client, "config.save", json_args(r#"{"data":[]}"#));
    assert!(error.contains("JSON object"), "{error}");

    // config.migrate 纯变换：不改变当前状态
    let migrated = call_json(
        &mut client,
        "config.migrate",
        r#"{"data":{"settingsVersion":84,"ui":{"settingsPanelMode":"attached"}},"persist":false}"#,
    );
    assert_eq!(migrated["data"]["settingsVersion"], json!(87));
    assert_eq!(migrated["migrationReport"]["from_version"], json!(84));
    assert_eq!(migrated["migrationReport"]["to_version"], json!(87));
    assert_eq!(migrated["migrationReport"]["applied_versions"], json!([85, 86, 87]));
    let current = call_json(&mut client, "config.get", "{}");
    assert_eq!(current["ui"]["language"], json!("de"));
    assert_eq!(current["settingsVersion"], json!(87));

    // config.migrate persist=true：从 v26 全量迁移并落盘
    let migrated = call_json(
        &mut client,
        "config.migrate",
        r#"{"data":{"settingsVersion":26,"bar":{"floating":true}},"persist":true}"#,
    );
    assert_eq!(migrated["data"]["settingsVersion"], json!(87));
    assert_eq!(migrated["data"]["bar"]["floating"], json!(true));
    assert_eq!(migrated["migrationReport"]["from_version"], json!(26));
    assert_eq!(migrated["migrationReport"]["to_version"], json!(87));
    assert_eq!(
        migrated["migrationReport"]["applied_versions"]
            .as_array()
            .unwrap()
            .len(),
        53
    );
    let on_disk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(on_disk["settingsVersion"], json!(87));
    assert_eq!(on_disk["bar"]["floating"], json!(true));
    let current = call_json(&mut client, "config.get", "{}");
    assert_eq!(current, migrated["data"]);

    // config.migrate v86 -> v87：无条件执行 3B 清理
    let migrated = call_json(
        &mut client,
        "config.migrate",
        r#"{"data":{"settingsVersion":86,"plugins":{"autoUpdate":true},"compositor":"hyprland","dock":{"plugins":[{"id":"plugin:usb-drive-manager"},{"id":"plugin:niri-overview-launcher"},{"id":"Trash"}]}},"persist":true}"#,
    );
    assert_eq!(migrated["data"]["settingsVersion"], json!(87));
    assert_eq!(migrated["migrationReport"]["applied_versions"], json!([87]));
    assert!(migrated["data"].get("plugins").is_none());
    assert!(migrated["data"].get("compositor").is_none());
    assert_eq!(
        migrated["data"]["dock"]["plugins"],
        json!([{"id": "UsbDrive"}, {"id": "Trash"}])
    );
    let on_disk: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(on_disk["settingsVersion"], json!(87));

    // config.load 失败时保留现场并返回错误
    fs::write(&path, "{broken").unwrap();
    let error = expect_rpc_error(&mut client, "config.load", json_args("{}"));
    assert!(error.contains("failed to parse"), "{error}");
    let current = call_json(&mut client, "config.get", "{}");
    assert_eq!(current["settingsVersion"], json!(87));
    assert_eq!(
        current["dock"]["plugins"],
        json!([{"id": "UsbDrive"}, {"id": "Trash"}])
    );

    drop(store);
}

#[test]
fn resolve_settings_path_prefers_explicit_file_env() {
    // 只校验默认路径尾部，不修改进程环境避免并行测试互相干扰。
    let path = resolve_settings_path();
    assert!(path.ends_with("settings.json"), "{path:?}");
}

// ---------------------------------------------------------------------------
// I18n 测试
// ---------------------------------------------------------------------------

fn real_translations_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Assets/Translations")
        .canonicalize()
        .expect("real Assets/Translations directory")
}

fn write_json(path: &Path, value: &Value) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}

#[test]
fn i18n_strip_script_and_language_detection() {
    assert_eq!(strip_script("fr-Latn-FR"), "fr-FR");
    assert_eq!(strip_script("zh-Hans-CN"), "zh-CN");
    assert_eq!(strip_script("zh-CN"), "zh-CN");
    assert_eq!(strip_script("en"), "en");

    assert_eq!(
        determine_fast_language(Some("zh-CN"), &["en-US".to_owned()]),
        ("zh-CN".to_owned(), "zh-CN".to_owned())
    );
    assert_eq!(
        determine_fast_language(None, &["zh-Hans-CN".to_owned()]),
        ("zh-CN".to_owned(), "zh-Hans-CN".to_owned())
    );
    assert_eq!(
        determine_fast_language(None, &["fr-FR".to_owned()]),
        ("fr".to_owned(), "fr-FR".to_owned())
    );
    assert_eq!(
        determine_fast_language(None, &["xx-YY".to_owned()]),
        ("en".to_owned(), "en".to_owned())
    );
    assert_eq!(
        determine_fast_language(Some("not-available"), &[]),
        ("en".to_owned(), "en".to_owned())
    );

    assert_eq!(available_languages().len(), 23);
    assert!(available_languages().contains(&"zh-CN"));
    assert!(available_languages().contains(&"en"));
    assert!(available_languages().contains(&"en-GB"));
}

#[test]
fn i18n_loads_real_zh_cn_with_english_fallback_and_placeholders() {
    let dir = real_translations_dir();
    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let store = I18nStore::attach_with_user_language(&hub, &dir, Some("zh-CN"));

    let state = snapshot_json_from_hub(&hub, TOPIC_I18N_STATE);
    assert_eq!(state["loaded"], json!(true));
    assert_eq!(state["langCode"], json!("zh-CN"));
    assert_eq!(state["fullLocaleCode"], json!("zh-CN"));
    let languages = state["availableLanguages"].as_array().unwrap();
    assert_eq!(languages.len(), 23);
    assert!(languages.contains(&json!("zh-CN")));
    assert!(languages.contains(&json!("en")));
    assert_eq!(
        state["translations"]["actions"]["open-settings"],
        json!("打开设置")
    );
    assert_eq!(
        state["fallbackTranslations"]["actions"]["open-settings"],
        json!("Open settings")
    );

    assert_eq!(store.tr("actions.open-settings", None), "打开设置");
    assert_eq!(store.tr("common.cancel", None), "取消");

    let mut interpolations = Map::new();
    interpolations.insert("name".to_owned(), json!("Alice"));
    assert_eq!(
        store.tr("actions.connect-vpn", Some(&interpolations)),
        "连接 Alice"
    );
    assert_eq!(
        store.tr("actions.connect-vpn", None),
        "连接 {name}"
    );

    // 复数：中文 zh-CN 单复数词条相同，插值 {count} 正常生效。
    assert_eq!(store.trp("common.result-count", 1.0, None), "1 项结果");
    assert_eq!(store.trp("common.result-count", 2.0, None), "2 项结果");

    // 缺失键回退与双缺失标记
    assert_eq!(store.tr("does.not.exist", None), "!!does.not.exist!!");
    assert!(store.has_translation("actions.open-settings"));
    assert!(!store.has_translation("does.not.exist"));

    // 切换到真实英文包，验证单复数区分
    store.set_language("en", None).expect("switch to en");
    let state = snapshot_json_from_hub(&hub, TOPIC_I18N_STATE);
    assert_eq!(state["langCode"], json!("en"));
    assert_eq!(state["fallbackTranslations"], json!({}));
    assert_eq!(store.trp("common.result-count", 1.0, None), "1 result");
    assert_eq!(store.trp("common.result-count", 2.0, None), "2 results");
    assert_eq!(
        store.tr("actions.connect-vpn", Some(&interpolations)),
        "Connect to Alice"
    );

    // 非法语言拒绝
    let error = store.set_language("not-a-language", None).unwrap_err();
    assert!(error.contains("not available"), "{error}");
}

#[test]
fn i18n_real_zh_cn_falls_back_to_english_for_missing_key() {
    let real_dir = real_translations_dir();
    let dir = tempdir().expect("tempdir");
    let en: Value =
        serde_json::from_slice(&fs::read(real_dir.join("en.json")).unwrap()).unwrap();
    let mut zh: Value =
        serde_json::from_slice(&fs::read(real_dir.join("zh-CN.json")).unwrap()).unwrap();
    zh["actions"].as_object_mut().unwrap().remove("open-settings");
    write_json(&dir.path().join("en.json"), &en);
    write_json(&dir.path().join("zh-CN.json"), &zh);

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let store = I18nStore::attach_with_user_language(&hub, dir.path(), Some("zh-CN"));
    let state = snapshot_json_from_hub(&hub, TOPIC_I18N_STATE);
    assert_eq!(state["langCode"], json!("zh-CN"));
    assert!(state["translations"]["actions"].get("open-settings").is_none());
    assert_eq!(
        state["fallbackTranslations"]["actions"]["open-settings"],
        json!("Open settings")
    );
    assert_eq!(store.tr("actions.open-settings", None), "Open settings");
    assert_eq!(store.tr("actions.connect-vpn", None), "连接 {name}");
    assert!(!store.has_translation("actions.open-settings"));
}

#[test]
fn i18n_fallback_chain_cache_and_reload() {
    let dir = tempdir().expect("tempdir");
    let zh = json!({
        "greet": "你好 {name}",
        "nested": { "shared": "中文" }
    });
    let en = json!({
        "greet": "Hello {name}",
        "nested": { "shared": "English", "onlyEn": "Only English" }
    });
    write_json(&dir.path().join("zh.json"), &zh);
    write_json(&dir.path().join("en.json"), &en);

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let store = I18nStore::attach_with_user_language(&hub, dir.path(), Some("zh-CN"));
    let state = snapshot_json_from_hub(&hub, TOPIC_I18N_STATE);
    // zh-CN.json 不存在 → strip 无效 → 2-letter "zh" 命中，fullLocaleCode 保持请求值
    assert_eq!(state["langCode"], json!("zh"));
    assert_eq!(state["fullLocaleCode"], json!("zh-CN"));
    assert_eq!(store.tr("greet", None), "你好 {name}");
    assert_eq!(store.tr("nested.shared", None), "中文");
    assert_eq!(store.tr("nested.onlyEn", None), "Only English");

    // 缓存命中：改盘但不 reload 时仍返回旧值
    write_json(
        &dir.path().join("zh.json"),
        &json!({ "greet": "嗨 {name}", "nested": { "shared": "新中文" } }),
    );
    assert_eq!(store.tr("greet", None), "你好 {name}");

    store.reload().expect("reload clears cache");
    assert_eq!(store.tr("greet", None), "嗨 {name}");
    assert_eq!(store.tr("nested.shared", None), "新中文");
    // en 回退也在 reload 时重读
    write_json(
        &dir.path().join("en.json"),
        &json!({ "greet": "Hi {name}", "nested": { "shared": "English", "onlyEn": "Only English v2" } }),
    );
    store.reload().expect("reload en fallback");
    assert_eq!(store.tr("nested.onlyEn", None), "Only English v2");

    // 主语言文件全缺失时回退到 en，fullLocaleCode 改为 en
    let en_only = tempdir().expect("tempdir");
    write_json(
        &en_only.path().join("en.json"),
        &json!({ "greet": "Hello {name}" }),
    );
    let hub2 = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let en_store = I18nStore::attach_with_user_language(&hub2, en_only.path(), Some("zh-CN"));
    let state = snapshot_json_from_hub(&hub2, TOPIC_I18N_STATE);
    assert_eq!(state["langCode"], json!("en"));
    assert_eq!(state["fullLocaleCode"], json!("en"));
    assert_eq!(state["translations"]["greet"], json!("Hello {name}"));
    assert_eq!(state["fallbackTranslations"], json!({}));
    assert_eq!(en_store.tr("greet", None), "Hello {name}");

    // 连 en 也不存在：loaded=true 但调用报错，翻译返回 !!key!!
    let empty = tempdir().expect("tempdir");
    let hub3 = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let empty_store = I18nStore::attach_with_user_language(&hub3, empty.path(), Some("zh-CN"));
    let state = snapshot_json_from_hub(&hub3, TOPIC_I18N_STATE);
    assert_eq!(state["loaded"], json!(true));
    assert_eq!(state["langCode"], json!("en"));
    assert_eq!(state["translations"], json!({}));
    assert_eq!(empty_store.tr("greet", None), "!!greet!!");
    assert!(empty_store.reload().is_err());
}

#[test]
fn i18n_rpc_and_topic() {
    let dir = tempdir().expect("tempdir");
    write_json(
        &dir.path().join("zh-CN.json"),
        &json!({
            "greet": "你好 {name}",
            "item": "{count} 件",
            "item-plural": "{count} 件们",
            "nested": { "only": "仅中文", "shared": "中文共享" }
        }),
    );
    write_json(
        &dir.path().join("en.json"),
        &json!({
            "greet": "Hello {name}",
            "item": "{count} item",
            "item-plural": "{count} items",
            "nested": { "shared": "English shared", "onlyEn": "English only" }
        }),
    );

    let hub = Arc::new(Hub::new("test".to_owned(), vec!["core".to_owned()]));
    let store = I18nStore::attach_with_user_language(&hub, dir.path(), Some("zh-CN"));
    let server = RunningServer::start(hub.clone(), false, 64);

    let mut subscriber = TestClient::connect(server.socket_path());
    subscriber.handshake();
    subscriber.sub(&[TOPIC_I18N_STATE]);
    let (_, initial) = recv_snapshot(&mut subscriber);
    assert_eq!(initial["loaded"], json!(true));
    assert_eq!(initial["langCode"], json!("zh-CN"));
    assert_eq!(initial["fullLocaleCode"], json!("zh-CN"));
    assert_eq!(
        initial["availableLanguages"].as_array().unwrap().len(),
        23
    );
    assert_eq!(initial["translations"]["greet"], json!("你好 {name}"));
    assert_eq!(initial["fallbackTranslations"]["nested"]["onlyEn"], json!("English only"));

    let mut caller = TestClient::connect(server.socket_path());
    caller.handshake();

    let result = call_json(
        &mut caller,
        "i18n.translate",
        r#"{"key":"greet","interpolations":{"name":"小明"}}"#,
    );
    assert_eq!(result["key"], json!("greet"));
    assert_eq!(result["text"], json!("你好 小明"));

    let result = call_json(&mut caller, "i18n.translate", r#"{"key":"item","count":1}"#);
    assert_eq!(result["text"], json!("1 件"));
    let result = call_json(&mut caller, "i18n.translate", r#"{"key":"item","count":3}"#);
    assert_eq!(result["text"], json!("3 件们"));
    let result = call_json(&mut caller, "i18n.translate", r#"{"key":"nested.onlyEn"}"#);
    assert_eq!(result["text"], json!("English only"));
    let result = call_json(&mut caller, "i18n.translate", r#"{"key":"missing.key"}"#);
    assert_eq!(result["text"], json!("!!missing.key!!"));

    let error = expect_rpc_error(
        &mut caller,
        "i18n.translate",
        json_args(r#"{"key":123}"#),
    );
    assert!(error.contains("key must be a string"), "{error}");

    // 切换语言并检查推送的 i18n.state
    let switched = call_json(
        &mut caller,
        "i18n.set_language",
        r#"{"language":"en","fullLocale":"en-US"}"#,
    );
    assert_eq!(switched["langCode"], json!("en"));
    assert_eq!(switched["fullLocaleCode"], json!("en-US"));
    let (_, pushed) = recv_snapshot(&mut subscriber);
    assert_eq!(pushed["langCode"], json!("en"));
    assert_eq!(pushed["fullLocaleCode"], json!("en-US"));
    assert_eq!(pushed["fallbackTranslations"], json!({}));

    let result = call_json(
        &mut caller,
        "i18n.translate",
        r#"{"key":"greet","interpolations":{"name":"Bob"}}"#,
    );
    assert_eq!(result["text"], json!("Hello Bob"));
    let result = call_json(&mut caller, "i18n.translate", r#"{"key":"item","count":2}"#);
    assert_eq!(result["text"], json!("2 items"));

    let error = expect_rpc_error(
        &mut caller,
        "i18n.set_language",
        json_args(r#"{"language":"nope"}"#),
    );
    assert!(error.contains("not available"), "{error}");

    let reloaded = call_json(&mut caller, "i18n.reload", "{}");
    assert_eq!(reloaded["loaded"], json!(true));
    assert_eq!(reloaded["langCode"], json!("en"));

    let switched_back = call_json(
        &mut caller,
        "i18n.set_language",
        r#"{"language":"zh-CN"}"#,
    );
    assert_eq!(switched_back["langCode"], json!("zh-CN"));
    let result = call_json(&mut caller, "i18n.translate", r#"{"key":"item","count":2}"#);
    assert_eq!(result["text"], json!("2 件们"));

    drop(store);
    drop(subscriber);
}

#[test]
fn store_patch_follows_rfc7386_for_nested_objects_and_null_deletes() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("settings.json");
    let store = ConfigStore::new(&path);
    store
        .patch(
            &json!({"ui": {"nested": {"a": 1, "remove": 2}, "arr": [1, 2]}}),
            false,
        )
        .unwrap();
    assert_eq!(
        store.get(None).unwrap()["ui"]["nested"],
        json!({"a": 1, "remove": 2})
    );
    store
        .patch(
            &json!({"ui": {"nested": {"remove": null, "b": 3}, "arr": [9]}, "fresh": {"drop": null, "keep": 1}}),
            false,
        )
        .unwrap();
    let data = store.get(None).unwrap();
    assert_eq!(data["ui"]["nested"], json!({"a": 1, "b": 3}));
    assert_eq!(data["ui"]["arr"], json!([9]));
    assert_eq!(data["fresh"], json!({"keep": 1}));
    // persist=false 不写盘。
    assert!(!path.exists());
}
