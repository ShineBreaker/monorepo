//! settings.json 的版本化迁移：原 `Commons/Migrations/Migration27..86.qml` 的
//! Rust 移植（v86 为剪贴板 watch 命令键清理），v87 为 3B 插件/旧合成器清理。
//!
//! 迁移按版本号严格递增执行；每个迁移完成后把 `settingsVersion` 推进到该版本，
//! 全部结束后落在当前 `Commons/Settings.qml` 声明的 [`LATEST_VERSION`]（87）上。
//! 旧版本输入会依次跑过其后所有迁移（包括 no-op 的占位版本），
//! `applied_versions` 完整记录执行过的版本。
//!
//! 有 5 个迁移（v36/v44/v46/v47/v49）在原 QML 里只做文件系统副作用，没有
//! JSON 变换；纯 JSON 迁移不触碰磁盘，只把跳过信息写入 `warnings`。

use serde_json::{Map, Value};

/// 与 `Commons/Settings.qml` 的 `settingsVersion` 对齐的最新版本。
pub const LATEST_VERSION: u32 = 87;

/// 注册表登记的全部版本（按递增顺序，共 53 个）。
pub const MIGRATION_VERSIONS: &[u32] = &[
    27, 28, 32, 33, 35, 36, 37, 38, 40, 42, 43, 44, 45, 46, 47, 48, 49, 50, 53, 54, 55, 56, 57,
    58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80,
    81, 82, 83, 84, 85, 86, 87,
];

/// 迁移结果摘要。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationReport {
    pub from_version: u32,
    pub to_version: u32,
    pub applied_versions: Vec<u32>,
    pub warnings: Vec<String>,
}

impl MigrationReport {
    /// 转成 JSON 对象（字段名与结构体字段一致：`from_version` 等）。
    pub fn to_json_value(&self) -> Value {
        let applied = Value::Array(
            self.applied_versions
                .iter()
                .map(|version| uint_value(*version))
                .collect(),
        );
        let warnings = Value::Array(
            self.warnings
                .iter()
                .cloned()
                .map(Value::String)
                .collect(),
        );
        let mut map = Map::new();
        map.insert(
            "from_version".to_owned(),
            uint_value(self.from_version),
        );
        map.insert("to_version".to_owned(), uint_value(self.to_version));
        map.insert("applied_versions".to_owned(), applied);
        map.insert("warnings".to_owned(), warnings);
        Value::Object(map)
    }
}

/// 3B 中移除的合成器后端名（清理模板条目与遗留 compositor 配置）。
pub const DROPPED_LEGACY_COMPOSITORS: &[&str] = &["hyprland", "labwc", "mango"];

/// 当前迁移链的最新版本号（与 QML `settingsVersion` 保持一致）。
pub fn latest_version() -> u32 {
    LATEST_VERSION
}

/// 以宽松规则读取配置里的 `settingsVersion`：缺失或非法值按 0 处理。
pub fn read_settings_version(settings: &Value) -> u32 {
    match settings.get("settingsVersion") {
        Some(Value::Number(number)) => number_to_version(number),
        _ => 0,
    }
}

/// 对 `settings` 执行 v27..=v87 版本化迁移。
pub fn migrate_value(settings: &mut Value) -> MigrationReport {
    let mut warnings = Vec::new();
    if !settings.is_object() {
        warnings.push("settings root is not a JSON object; no migrations applied".to_owned());
        return MigrationReport {
            from_version: 0,
            to_version: 0,
            applied_versions: Vec::new(),
            warnings,
        };
    }

    let (raw_version, version_valid) = read_migration_version(settings);
    let from_version = if version_valid {
        raw_version
    } else {
        let raw = settings
            .get("settingsVersion")
            .map(Value::to_string)
            .unwrap_or_else(|| "missing".to_owned());
        warnings.push(format!(
            "invalid settingsVersion ({raw}); assuming 0 before migrating"
        ));
        0
    };

    let mut current = from_version;
    let mut applied_versions = Vec::new();

    for &version in MIGRATION_VERSIONS {
        if current < version {
            apply_migration(version, settings, &mut warnings);
            current = version;
            applied_versions.push(version);
            set_settings_version(settings, version);
        }
    }

    MigrationReport {
        from_version,
        to_version: current,
        applied_versions,
        warnings,
    }
}

fn read_migration_version(settings: &Value) -> (u32, bool) {
    match settings.get("settingsVersion") {
        None => (0, true),
        Some(Value::Number(number)) => {
            if let Some(version) = number_to_version_checked(number) {
                (version, true)
            } else {
                (0, false)
            }
        }
        Some(Value::String(text)) => match text.trim().parse::<u32>() {
            Ok(version) => (version, true),
            Err(_) => (0, false),
        },
        Some(_) => (0, false),
    }
}

fn number_to_version(number: &serde_json::Number) -> u32 {
    number_to_version_checked(number).unwrap_or(0)
}

fn number_to_version_checked(number: &serde_json::Number) -> Option<u32> {
    if let Some(unsigned) = number.as_u64() {
        return u32::try_from(unsigned).ok();
    }
    if let Some(signed) = number.as_i64() {
        return u32::try_from(signed).ok();
    }
    let float = number.as_f64()?;
    if float.is_finite()
        && float.fract() == 0.0
        && (0.0..=(f64::from(u32::MAX))).contains(&float)
    {
        Some(float as u32)
    } else {
        None
    }
}

fn set_settings_version(settings: &mut Value, version: u32) {
    if let Some(root) = settings.as_object_mut() {
        root.insert("settingsVersion".to_owned(), uint_value(version));
    }
}

fn uint_value(value: u32) -> Value {
    Value::Number(u64::from(value).into())
}

fn apply_migration(version: u32, settings: &mut Value, warnings: &mut Vec<String>) {
    match version {
        27 => migrate_27(settings),
        28 => migrate_28(settings),
        32 => migrate_32(settings),
        33 => migrate_33(settings),
        35 => migrate_35(settings),
        36 => warnings.push(
            "v36: skipped cache/emoji_usage.json cleanup (filesystem side effect)".to_owned(),
        ),
        37 => migrate_37(settings),
        38 => migrate_38(settings),
        40 => migrate_40(settings),
        42 => migrate_42(settings),
        43 => migrate_43(settings),
        44 => warnings.push(
            "v44: skipped config/pam/password.conf update (filesystem side effect)".to_owned(),
        ),
        45 => migrate_45(settings),
        46 => warnings.push(
            "v46: skipped removal of legacy config/pam directory (filesystem side effect)"
                .to_owned(),
        ),
        47 => warnings.push(
            "v47: skipped cache/network_stats.json removal (filesystem side effect)".to_owned(),
        ),
        48 => migrate_48(settings),
        49 => warnings.push(
            "v49: skipped cache/launcher_app_usage.json removal (filesystem side effect)"
                .to_owned(),
        ),
        50 => migrate_50(settings),
        53 => migrate_53(settings),
        54 => migrate_54(settings),
        55 => migrate_55(settings),
        56 => {}
        57 => migrate_57(settings),
        58 => migrate_58(settings),
        59 => migrate_59(settings),
        60 => migrate_60(settings),
        61 => migrate_61(settings),
        62 => migrate_62(settings),
        63 => migrate_63(settings),
        64 => migrate_64(settings),
        65 => migrate_65(settings),
        66 => migrate_66(settings),
        67 => migrate_67(settings),
        68 => migrate_68(settings),
        69 => {}
        70 => migrate_70(settings),
        71 => {}
        72 => migrate_72(settings),
        73 => migrate_73(settings),
        74 => migrate_74(settings),
        75 => migrate_75(settings),
        76 => migrate_76(settings),
        77 => migrate_77(settings),
        78 => migrate_78(settings),
        79 => migrate_79(settings),
        80 => migrate_80(settings),
        81 => migrate_81(settings),
        82 | 83 => migrate_brightness_card(settings),
        84 => migrate_84(settings),
        85 => migrate_85(settings),
        86 => migrate_86(settings),
        87 => migrate_87(settings),
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// JSON 辅助函数
// ---------------------------------------------------------------------------

fn object_ref<'a>(value: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    value.as_object()?.get(key)?.as_object()
}

fn object_mut<'a>(value: &'a mut Value, key: &str) -> Option<&'a mut Map<String, Value>> {
    value.as_object_mut()?.get_mut(key)?.as_object_mut()
}

fn ensure_object_value(value: &mut Value) -> &mut Map<String, Value> {
    if !matches!(value, Value::Object(_)) {
        *value = Value::Object(Map::new());
    }
    match value {
        Value::Object(map) => map,
        _ => unreachable!("value was just replaced with an object"),
    }
}

/// 确保顶层 section 是对象，并返回其可变引用（缺失或非对象时替换为空对象）。
fn ensure_object<'a>(settings: &'a mut Value, key: &str) -> &'a mut Map<String, Value> {
    let root = ensure_object_value(settings);
    if !matches!(root.get(key), Some(Value::Object(_))) {
        root.insert(key.to_owned(), Value::Object(Map::new()));
    }
    match root.get_mut(key) {
        Some(Value::Object(map)) => map,
        _ => unreachable!("section was just replaced with an object"),
    }
}

fn field_is_missing(settings: &Value, section: &str, key: &str) -> bool {
    object_ref(settings, section).map_or(true, |map| !map.contains_key(key))
}

/// JS 真值语义（迁移判断沿用 QML 的 `if (value)` 行为）。
fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().map_or(false, |v| v != 0.0 && !v.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// JS `Math.round` 语义（正无穷方向取半），用于 v38 的边距换算。
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn insert_string(map: &mut Map<String, Value>, key: &str, value: &str) {
    map.insert(key.to_owned(), Value::String(value.to_owned()));
}

fn set_if_missing(settings: &mut Value, section: &str, key: &str, default: Value) {
    if field_is_missing(settings, section, key) {
        ensure_object(settings, section).insert(key.to_owned(), default);
    }
}

// ---------------------------------------------------------------------------
// v27..v87 逐条迁移
// ---------------------------------------------------------------------------

fn migrate_27(settings: &mut Value) {
    let Some(ui) = object_mut(settings, "ui") else {
        return;
    };
    let Some(attach) = ui.get("settingsPanelAttachToBar") else {
        return;
    };
    let mode = if attach.as_bool() == Some(true) {
        "attached"
    } else {
        "centered"
    };
    insert_string(ui, "settingsPanelMode", mode);
}

fn migrate_28(settings: &mut Value) {
    let Some(widgets) = settings
        .as_object_mut()
        .and_then(|root| root.get_mut("bar"))
        .and_then(Value::as_object_mut)
        .and_then(|bar| bar.get_mut("widgets"))
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    for section in ["left", "center", "right"] {
        let Some(Value::Array(list)) = widgets.get_mut(section) else {
            continue;
        };
        for widget in list.iter_mut() {
            let Some(old) = widget.as_object() else {
                continue;
            };
            if old.get("id").and_then(Value::as_str) != Some("TaskbarGrouped") {
                continue;
            }
            let mut replacement = Map::new();
            replacement.insert("id".to_owned(), Value::String("Workspace".to_owned()));
            replacement.insert("showApplications".to_owned(), Value::Bool(true));
            let label_mode = match old.get("labelMode") {
                Some(value) if js_truthy(value) => value.clone(),
                _ => Value::String("index".to_owned()),
            };
            replacement.insert("labelMode".to_owned(), label_mode);
            let hide_unoccupied = match old.get("hideUnoccupied") {
                Some(value) if js_truthy(value) => value.clone(),
                _ => Value::Bool(false),
            };
            replacement.insert("hideUnoccupied".to_owned(), hide_unoccupied);
            let show_labels_only = match old.get("showLabelsOnlyWhenOccupied") {
                Some(value) if !value.is_null() => value.clone(),
                _ => Value::Bool(true),
            };
            replacement.insert(
                "showLabelsOnlyWhenOccupied".to_owned(),
                show_labels_only,
            );
            let colorize_icons = match old.get("colorizeIcons") {
                Some(value) if js_truthy(value) => value.clone(),
                _ => Value::Bool(false),
            };
            replacement.insert("colorizeIcons".to_owned(), colorize_icons);
            *widget = Value::Object(replacement);
        }
    }
}

fn migrate_32(settings: &mut Value) {
    let Some(system_monitor) = object_mut(settings, "systemMonitor") else {
        return;
    };
    let Some(value) = system_monitor.get("enableNvidiaGpu").cloned() else {
        return;
    };
    system_monitor.insert("enableDgpuMonitoring".to_owned(), value);
}

fn migrate_33(settings: &mut Value) {
    ensure_object(settings, "wallpaper")
        .insert("wallpaperChangeMode".to_owned(), Value::String("random".to_owned()));
}

fn migrate_35(settings: &mut Value) {
    let transparent = object_ref(settings, "bar")
        .and_then(|bar| bar.get("transparent"))
        .and_then(Value::as_bool);
    if transparent != Some(true) {
        return;
    }
    if let Some(bar) = object_mut(settings, "bar") {
        bar.insert("backgroundOpacity".to_owned(), uint_value(0));
        bar.insert("useSeparateOpacity".to_owned(), Value::Bool(true));
    }
}

fn migrate_37(settings: &mut Value) {
    for path in [
        "/bar/widgets/left",
        "/bar/widgets/center",
        "/bar/widgets/right",
        "/controlCenter/shortcuts/left",
        "/controlCenter/shortcuts/right",
    ] {
        if let Some(Value::Array(list)) = settings.pointer_mut(path) {
            migrate_wifi_entries(list);
        }
    }
}

fn migrate_wifi_entries(list: &mut [Value]) {
    for item in list.iter_mut() {
        match item {
            Value::String(text) if text == "WiFi" => {
                *text = "Network".to_owned();
            }
            Value::Object(map) => {
                if map.contains_key("id") {
                    if map.get("id").and_then(Value::as_str) == Some("WiFi") {
                        map.insert("id".to_owned(), Value::String("Network".to_owned()));
                    }
                } else if map.get("widgetId").and_then(Value::as_str) == Some("WiFi") {
                    map.insert("widgetId".to_owned(), Value::String("Network".to_owned()));
                }
            }
            _ => {}
        }
    }
}

fn migrate_38(settings: &mut Value) {
    let Some(bar) = object_mut(settings, "bar") else {
        return;
    };
    for key in ["marginVertical", "marginHorizontal"] {
        let converted = match bar.get(key).and_then(Value::as_f64) {
            Some(value) if value <= 1.0 => {
                let rounded = js_round(value * 18.0);
                Some(rounded as i64)
            }
            _ => None,
        };
        if let Some(rounded) = converted {
            bar.insert(key.to_owned(), Value::Number(rounded.into()));
        }
    }
}

fn migrate_40(settings: &mut Value) {
    let template_ids = [
        "gtk",
        "qt",
        "kcolorscheme",
        "alacritty",
        "kitty",
        "ghostty",
        "foot",
        "wezterm",
        "fuzzel",
        "discord",
        "pywalfox",
        "vicinae",
        "walker",
        "code",
        "spicetify",
        "telegram",
        "cava",
        "yazi",
        "emacs",
        "niri",
        "hyprland",
        "mango",
        "zed",
        "helix",
        "zenBrowser",
    ];
    let Some(templates) = object_mut(settings, "templates") else {
        return;
    };
    if matches!(templates.get("activeTemplates"), Some(Value::Array(_))) {
        return;
    }
    let mut active = Vec::new();
    for template_id in template_ids {
        if templates.get(template_id).and_then(Value::as_bool) == Some(true) {
            let mut entry = Map::new();
            entry.insert("id".to_owned(), Value::String(template_id.to_owned()));
            entry.insert("enabled".to_owned(), Value::Bool(true));
            active.push(Value::Object(entry));
        }
    }
    templates.insert("activeTemplates".to_owned(), Value::Array(active));
}

fn migrate_42(settings: &mut Value) {
    let Some(wallpaper) = object_mut(settings, "wallpaper") else {
        return;
    };
    if wallpaper.contains_key("automationEnabled") {
        return;
    }
    let value = match wallpaper.get("randomEnabled") {
        None | Some(Value::Null) => Value::Bool(false),
        Some(value) => value.clone(),
    };
    wallpaper.insert("automationEnabled".to_owned(), value);
}

fn migrate_43(settings: &mut Value) {
    let Some(wallpaper) = object_mut(settings, "wallpaper") else {
        return;
    };
    if wallpaper.contains_key("viewMode") {
        return;
    }
    let recursive = match wallpaper.get("recursiveSearch") {
        Some(Value::Null) | None => false,
        Some(value) => js_truthy(value),
    };
    let mode = if recursive { "recursive" } else { "single" };
    insert_string(wallpaper, "viewMode", mode);
}

fn migrate_45(settings: &mut Value) {
    let floating = object_ref(settings, "bar")
        .and_then(|bar| bar.get("floating"))
        .map(js_truthy)
        .unwrap_or(false);
    let value = if floating { "floating" } else { "simple" };
    insert_string(ensure_object(settings, "bar"), "barType", value);
}

fn migrate_48(settings: &mut Value) {
    let warning = object_ref(settings, "notifications")
        .and_then(|notifications| notifications.get("batteryWarningThreshold"))
        .cloned();
    let critical = object_ref(settings, "notifications")
        .and_then(|notifications| notifications.get("batteryCriticalThreshold"))
        .cloned();
    if warning.is_none() && critical.is_none() {
        return;
    }
    let system_monitor = ensure_object(settings, "systemMonitor");
    if let Some(value) = warning {
        system_monitor.insert("batteryWarningThreshold".to_owned(), value);
    }
    if let Some(value) = critical {
        system_monitor.insert("batteryCriticalThreshold".to_owned(), value);
    }
}

fn keybinds_mut(settings: &mut Value) -> Option<&mut Map<String, Value>> {
    settings
        .as_object_mut()?
        .get_mut("general")?
        .as_object_mut()?
        .get_mut("keybinds")?
        .as_object_mut()
}

fn migrate_50(settings: &mut Value) {
    let Some(keybinds) = keybinds_mut(settings) else {
        return;
    };
    for key in [
        "keyUp",
        "keyDown",
        "keyLeft",
        "keyRight",
        "keyEnter",
        "keyEscape",
    ] {
        if let Some(Value::String(binding)) = keybinds.get(key).cloned() {
            keybinds.insert(
                key.to_owned(),
                Value::Array(vec![Value::String(binding)]),
            );
        }
    }
}

fn migrate_53(settings: &mut Value) {
    let Some(options) = settings
        .pointer_mut("/sessionMenu/powerOptions")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    let has_any_keybind = options.iter().any(|option| {
        let Some(object) = option.as_object() else {
            return false;
        };
        match object.get("keybind") {
            Some(Value::String(text)) => !text.is_empty(),
            Some(value) => js_truthy(value),
            None => false,
        }
    });
    if has_any_keybind {
        return;
    }
    for option in options.iter_mut() {
        let Some(object) = option.as_object_mut() else {
            continue;
        };
        let action = object
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let keybind = match action.as_str() {
            "lock" => Some("1"),
            "suspend" => Some("2"),
            "hibernate" => Some("3"),
            "reboot" => Some("4"),
            "logout" => Some("5"),
            "shutdown" => Some("6"),
            _ => None,
        };
        if let Some(keybind) = keybind {
            insert_string(object, "keybind", keybind);
        }
    }
}

fn migrate_54(settings: &mut Value) {
    let Some(keybinds) = keybinds_mut(settings) else {
        return;
    };
    let should_insert = match keybinds.get("keyEnter") {
        Some(Value::Array(bindings)) => {
            bindings.first().and_then(Value::as_str) == Some("Return")
                && !bindings.iter().any(|value| value.as_str() == Some("Enter"))
        }
        _ => false,
    };
    if should_insert {
        if let Some(Value::Array(bindings)) = keybinds.get_mut("keyEnter") {
            let index = 1.min(bindings.len());
            bindings.insert(index, Value::String("Enter".to_owned()));
        }
    }
}

fn migrate_55(settings: &mut Value) {
    let value = object_ref(settings, "controlCenter")
        .and_then(|control_center| control_center.get("openAtMouseOnBarRightClick"))
        .cloned();
    let Some(value) = value else {
        return;
    };
    ensure_object(settings, "bar").insert("rightClickFollowMouse".to_owned(), value);
    if let Some(control_center) = object_mut(settings, "controlCenter") {
        control_center.remove("openAtMouseOnBarRightClick");
    }
}

fn migrate_57(settings: &mut Value) {
    let Some(audio) = object_mut(settings, "audio") else {
        return;
    };
    let Some(value) = audio.get("cavaFrameRate").cloned() else {
        return;
    };
    audio.insert("spectrumFrameRate".to_owned(), value);
}

fn migrate_58(settings: &mut Value) {
    let Some(dock) = object_mut(settings, "dock") else {
        return;
    };
    if dock.get("dockType").and_then(Value::as_str) == Some("static") {
        dock.insert("dockType".to_owned(), Value::String("attached".to_owned()));
    }
}

fn migrate_59(settings: &mut Value) {
    let Some(wallpaper) = object_mut(settings, "wallpaper") else {
        return;
    };
    let Some(Value::String(old_value)) = wallpaper.get("transitionType").cloned() else {
        return;
    };
    let new_value = match old_value.as_str() {
        "random" => Value::Array(
            [
                "fade", "disc", "stripes", "wipe", "pixelate", "honeycomb",
            ]
            .into_iter()
            .map(|value| Value::String(value.to_owned()))
            .collect(),
        ),
        "none" => Value::Array(Vec::new()),
        _ => Value::Array(vec![Value::String(old_value)]),
    };
    wallpaper.insert("transitionType".to_owned(), new_value);
}

fn migrate_60(settings: &mut Value) {
    let bar = object_ref(settings, "bar").cloned().unwrap_or_default();
    let position = match bar.get("position") {
        Some(value) if js_truthy(value) => value.clone(),
        _ => Value::String("top".to_owned()),
    };

    let mut plugins = Vec::new();
    if let Some(widgets) = bar.get("widgets").and_then(Value::as_object) {
        for section in ["left", "center", "right"] {
            if let Some(Value::Array(list)) = widgets.get(section) {
                for entry in list {
                    let Some(object) = entry.as_object() else {
                        continue;
                    };
                    let Some(id) = object.get("id") else {
                        continue;
                    };
                    if !js_truthy(id) {
                        continue;
                    }
                    let is_builtin = id
                        .as_str()
                        .map(|name| name == "Launcher" || name == "Taskbar")
                        .unwrap_or(false);
                    if !is_builtin {
                        plugins.push(entry.clone());
                    }
                }
            }
        }
    }

    let hide_mode = if bar.get("displayMode").and_then(Value::as_str) == Some("auto_hide") {
        "keep-hidden"
    } else {
        "keep-showing"
    };
    let icon_size = match bar.get("density").and_then(Value::as_str) {
        Some("comfortable") => 36,
        Some("spacious") => 48,
        _ => 30,
    };

    let dock = ensure_object(settings, "dock");
    insert_string(dock, "mode", "efficient");
    dock.insert("enabled".to_owned(), Value::Bool(true));
    dock.insert("position".to_owned(), position);
    if !plugins.is_empty() {
        dock.insert("plugins".to_owned(), Value::Array(plugins));
    }
    insert_string(dock, "hideMode", hide_mode);
    dock.insert("iconSize".to_owned(), Value::Number(i64::from(icon_size).into()));
}

fn migrate_61(settings: &mut Value) {
    ensure_object(settings, "dock").insert("windowPreviews".to_owned(), Value::Bool(true));
}

fn migrate_62(settings: &mut Value) {
    let launcher = ensure_object(settings, "appLauncher");
    insert_string(launcher, "mode", "fullscreen");
    insert_string(launcher, "displayMode", "free");
    launcher.insert("iconRatio".to_owned(), Value::from(0.5f64));
}

fn migrate_63(settings: &mut Value) {
    if let Some(osd) = object_mut(settings, "osd") {
        if osd.get("location").and_then(Value::as_str) == Some("bottom") {
            insert_string(osd, "location", "bottom_center");
        }
    }
    if let Some(notifications) = object_mut(settings, "notifications") {
        if notifications
            .get("normalUrgencyDuration")
            .and_then(Value::as_f64)
            == Some(8.0)
        {
            notifications.insert(
                "normalUrgencyDuration".to_owned(),
                Value::Number(5i64.into()),
            );
        }
    }
}

fn migrate_64(settings: &mut Value) {
    if let Some(ui) = object_mut(settings, "ui") {
        if ui.get("settingsPanelMode").and_then(Value::as_str) == Some("attached") {
            insert_string(ui, "settingsPanelMode", "controlCenter");
        }
    }
}

fn migrate_65(settings: &mut Value) {
    if let Some(general) = object_mut(settings, "general") {
        general.remove("showChangelogOnStartup");
        general.remove("telemetryEnabled");
    }

    if let Some(root) = settings.as_object_mut() {
        if let Some(performance) = root.remove("noctaliaPerformance") {
            root.insert("performance".to_owned(), performance);
        }
    }

    if let Some(location) = object_mut(settings, "location") {
        location.remove("weatherTaliaMascotAlways");
    }

    if let Some(hooks) = object_mut(settings, "hooks") {
        if let Some(value) = hooks.remove("noctaliaPerformanceModeEnabled") {
            hooks.insert("performanceModeEnabled".to_owned(), value);
        }
        if let Some(value) = hooks.remove("noctaliaPerformanceModeDisabled") {
            hooks.insert("performanceModeDisabled".to_owned(), value);
        }
    }

    rename_widget_entries(settings);
}

fn rename_widget_entries(node: &mut Value) {
    match node {
        Value::Array(items) => {
            for item in items {
                rename_widget_entries(item);
            }
        }
        Value::Object(map) => {
            if map.get("id").and_then(Value::as_str) == Some("NoctaliaPerformance") {
                map.insert("id".to_owned(), Value::String("PerformanceMode".to_owned()));
            }
            if let Some(value) = map.remove("showNoctaliaPerformance") {
                map.insert("showPerformanceMode".to_owned(), value);
            }
            let keys: Vec<String> = map
                .keys()
                .filter(|key| key.as_str() != "id")
                .cloned()
                .collect();
            for key in keys {
                if let Some(child) = map.get_mut(&key) {
                    rename_widget_entries(child);
                }
            }
        }
        _ => {}
    }
}

fn migrate_66(settings: &mut Value) {
    if let Some(location) = object_mut(settings, "location") {
        location.remove("weatherMascotAlways");
        location.remove("weatherTaliaMascotAlways");
    }
}

fn migrate_67(settings: &mut Value) {
    if let Some(general) = object_mut(settings, "general") {
        general.remove("showSessionButtonsOnLockScreen");
        general.remove("showHibernateOnLockScreen");
    }
}

fn migrate_68(settings: &mut Value) {
    if let Some(dock) = object_mut(settings, "dock") {
        dock.remove("windowPreviews");
    }
}

fn migrate_70(settings: &mut Value) {
    let raw_dock = object_ref(settings, "dock").cloned().unwrap_or_default();
    let raw_bar = object_ref(settings, "bar").cloned().unwrap_or_default();
    let mut writes: Vec<(&'static str, Value)> = Vec::new();

    if raw_dock.contains_key("displayMode") && !raw_dock.contains_key("hideMode") {
        let hide_mode = if raw_dock.get("displayMode").and_then(Value::as_str) == Some("auto_hide") {
            "keep-hidden"
        } else {
            "keep-showing"
        };
        writes.push(("hideMode", Value::String(hide_mode.to_owned())));
    }
    if raw_bar.contains_key("position") && !raw_dock.contains_key("position") {
        if let Some(value) = raw_bar.get("position").cloned() {
            writes.push(("position", value));
        }
    }
    if raw_bar.contains_key("monitors") && !raw_dock.contains_key("monitors") {
        if let Some(value) = raw_bar.get("monitors").cloned() {
            writes.push(("monitors", value));
        }
    }

    if !writes.is_empty() {
        let dock = ensure_object(settings, "dock");
        for (key, value) in writes {
            dock.insert(key.to_owned(), value);
        }
    }
}

fn migrate_72(settings: &mut Value) {
    insert_string(
        ensure_object(settings, "ui"),
        "settingsPanelMode",
        "controlCenter",
    );
}

fn migrate_73(settings: &mut Value) {
    let Some(bar) = object_mut(settings, "bar") else {
        return;
    };
    let display_mode_valid = match bar.get("displayMode") {
        None => true,
        Some(Value::String(mode)) => matches!(
            mode.as_str(),
            "always_visible" | "auto_hide" | "non_exclusive"
        ),
        Some(_) => false,
    };
    if !display_mode_valid {
        insert_string(bar, "displayMode", "always_visible");
    }
    let position_valid = match bar.get("position") {
        None => true,
        Some(Value::String(position)) => {
            matches!(position.as_str(), "top" | "bottom" | "left" | "right")
        }
        Some(_) => false,
    };
    if !position_valid {
        insert_string(bar, "position", "top");
    }
}

fn migrate_74(settings: &mut Value) {
    if field_is_missing(settings, "notifications", "doNotDisturb") {
        ensure_object(settings, "notifications")
            .insert("doNotDisturb".to_owned(), Value::Bool(false));
    }
    if field_is_missing(settings, "network", "ethernetDetailsViewMode") {
        insert_string(
            ensure_object(settings, "network"),
            "ethernetDetailsViewMode",
            "grid",
        );
    }
}

fn migrate_75(settings: &mut Value) {
    set_if_missing(
        settings,
        "ui",
        "transientSurface",
        Value::String("auto".to_owned()),
    );
    set_if_missing(settings, "ui", "transientOpacity", Value::from(1.0f64));
    set_if_missing(settings, "ui", "borderEmphasis", Value::from(1.0f64));
    set_if_missing(settings, "ui", "rowHeightScale", Value::from(1.0f64));
    set_if_missing(
        settings,
        "ui",
        "accentOverride",
        Value::String(String::new()),
    );
    set_if_missing(settings, "general", "shadowStrength", Value::from(1.0f64));
    set_if_missing(settings, "wallpaper", "blurSigma", Value::Number(0i64.into()));
}

fn migrate_76(settings: &mut Value) {
    set_if_missing(settings, "ui", "popupOpacity", Value::from(1.0f64));
    set_if_missing(settings, "dock", "backgroundOpacity", Value::from(1.0f64));
    let panel_opacity = object_ref(settings, "ui")
        .and_then(|ui| ui.get("panelBackgroundOpacity"))
        .and_then(Value::as_f64);
    if panel_opacity == Some(0.4) {
        ensure_object(settings, "ui")
            .insert("panelBackgroundOpacity".to_owned(), Value::from(0.65f64));
    }
    let dimmer_opacity = object_ref(settings, "general")
        .and_then(|general| general.get("dimmerOpacity"))
        .and_then(Value::as_f64);
    if dimmer_opacity == Some(0.2) {
        ensure_object(settings, "general")
            .insert("dimmerOpacity".to_owned(), Value::from(0.35f64));
    }
}

fn migrate_77(settings: &mut Value) {
    set_if_missing(settings, "dock", "pluginSpacing", Value::Number(4i64.into()));
    set_if_missing(settings, "dock", "fusedPlugins", Value::Bool(false));
}

fn migrate_78(settings: &mut Value) {
    if let Some(general) = object_mut(settings, "general") {
        general.remove("compactLockScreen");
    }
    if let Some(session_menu) = object_mut(settings, "sessionMenu") {
        session_menu.remove("position");
        session_menu.remove("showHeader");
        session_menu.remove("largeButtonsStyle");
        session_menu.remove("largeButtonsLayout");
    }
    if let Some(control_center) = object_mut(settings, "controlCenter") {
        control_center.remove("position");
    }
}

fn migrate_79(settings: &mut Value) {
    if field_is_missing(settings, "bar", "rightClickAction") {
        insert_string(
            ensure_object(settings, "bar"),
            "rightClickAction",
            "controlCenter",
        );
    }
    if field_is_missing(settings, "bar", "rightClickFollowMouse") {
        ensure_object(settings, "bar")
            .insert("rightClickFollowMouse".to_owned(), Value::Bool(true));
    }
    if field_is_missing(settings, "bar", "rightClickCommand") {
        insert_string(ensure_object(settings, "bar"), "rightClickCommand", "");
    }
}

fn migrate_80(settings: &mut Value) {
    // §6.1 豁免：死键清理（原 Migration80 同），不逐项登记 §6.1 表。
    const DOCK_KEYS: &[&str] = &[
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
    ];
    if let Some(dock) = object_mut(settings, "dock") {
        for key in DOCK_KEYS {
            dock.remove(*key);
        }
    }
    if let Some(general) = object_mut(settings, "general") {
        for key in [
            "boxRadiusRatio",
            "shadowDirection",
            "clockStyle",
            "clockFormat",
        ] {
            general.remove(key);
        }
        if let Some(keybinds) = general.get_mut("keybinds").and_then(Value::as_object_mut) {
            keybinds.remove("keyRemove");
        }
    }
    if let Some(location) = object_mut(settings, "location") {
        location.remove("showCalendarWeather");
    }
    if let Some(network) = object_mut(settings, "network") {
        network.remove("bluetoothDetailsViewMode");
        network.remove("disableDiscoverability");
    }
    if let Some(osd) = object_mut(settings, "osd") {
        osd.remove("backgroundOpacity");
    }
    if let Some(ui) = object_mut(settings, "ui") {
        ui.remove("settingsPanelSideBarCardStyle");
    }
    if let Some(wallpaper) = object_mut(settings, "wallpaper") {
        wallpaper.remove("hideWallpaperFilenames");
    }
}

fn migrate_81(settings: &mut Value) {
    let bar_type_is_floating = object_ref(settings, "bar")
        .and_then(|bar| bar.get("barType"))
        .and_then(Value::as_str)
        == Some("floating");
    if bar_type_is_floating {
        let bar = ensure_object(settings, "bar");
        insert_string(bar, "barType", "simple");
        bar.insert("floating".to_owned(), Value::Bool(true));
        return;
    }

    let (needs_simple, floating_missing) = match object_ref(settings, "bar") {
        Some(bar) => {
            let needs_simple = match bar.get("barType") {
                None => false,
                Some(Value::String(text)) => text != "simple" && text != "framed",
                Some(_) => true,
            };
            let floating_missing = !bar.contains_key("floating");
            (needs_simple, floating_missing)
        }
        None => (false, true),
    };
    if needs_simple || floating_missing {
        let bar = ensure_object(settings, "bar");
        if needs_simple {
            insert_string(bar, "barType", "simple");
        }
        if floating_missing {
            bar.insert("floating".to_owned(), Value::Bool(false));
        }
    }
}

fn migrate_brightness_card(settings: &mut Value) {
    let Some(cards) = settings
        .pointer_mut("/controlCenter/cards")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for card in cards.iter_mut() {
        let Some(object) = card.as_object_mut() else {
            continue;
        };
        if object.get("id").and_then(Value::as_str) != Some("brightness-card") {
            continue;
        }
        let enabled = object.get("enabled").map(js_truthy).unwrap_or(false);
        if !enabled {
            object.insert("enabled".to_owned(), Value::Bool(true));
            break;
        }
    }
}

fn migrate_84(settings: &mut Value) {
    let Some(favorites) = settings
        .pointer_mut("/wallpaper/favorites")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for entry in favorites.iter_mut() {
        let Some(object) = entry.as_object_mut() else {
            continue;
        };
        let appearance_valid = matches!(
            object.get("appearance").and_then(Value::as_str),
            Some("light" | "dark")
        );
        if !appearance_valid {
            let is_dark = object.get("darkMode").map(js_truthy).unwrap_or(false);
            insert_string(
                object,
                "appearance",
                if is_dark { "dark" } else { "light" },
            );
        }
        object.remove("darkMode");
    }
}

fn migrate_85(settings: &mut Value) {
    let insert_at = {
        let Some(plugins) = settings
            .pointer("/dock/plugins")
            .and_then(Value::as_array)
        else {
            return;
        };
        let present = plugins.iter().any(|plugin| {
            plugin
                .as_object()
                .and_then(|object| object.get("id"))
                .and_then(Value::as_str)
                == Some("plugin:usb-drive-manager")
        });
        if present {
            return;
        }
        let trash_index = plugins.iter().position(|plugin| {
            plugin
                .as_object()
                .and_then(|object| object.get("id"))
                .and_then(Value::as_str)
                == Some("Trash")
        });
        trash_index.unwrap_or(plugins.len())
    };
    let Some(plugins) = settings
        .pointer_mut("/dock/plugins")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    let mut entry = Map::new();
    insert_string(&mut entry, "id", "plugin:usb-drive-manager");
    plugins.insert(
        insert_at.min(plugins.len()),
        Value::Object(entry),
    );
}

/// v86：剪贴板历史改由 nosd-daemon 原生 Wayland data-control 监听，删除旧的
/// 用户可配置外部监听命令键（等价于原 `Commons/Migrations/Migration86.qml`）。
fn migrate_86(settings: &mut Value) {
    let Some(app_launcher) = object_mut(settings, "appLauncher") else {
        return;
    };
    app_launcher.remove("clipboardWatchTextCommand");
    app_launcher.remove("clipboardWatchImageCommand");
}

// ---------------------------------------------------------------------------
// v87：3B 清理废弃插件/废弃合成器遗留键
// ---------------------------------------------------------------------------

const LEGACY_USB_DRIVE_PLUGIN_ID: &str = "plugin:usb-drive-manager";
const USB_DRIVE_WIDGET_ID: &str = "UsbDrive";

fn migrate_87(settings: &mut Value) {
    if !settings.is_object() {
        return;
    }
    cleanup_legacy_plugins_and_compositors(settings);
}

fn cleanup_legacy_plugins_and_compositors(settings: &mut Value) -> bool {
    if !settings.is_object() {
        return false;
    }
    let mut changed = false;
    if let Some(root) = settings.as_object_mut() {
        changed |= root.remove("plugins").is_some();
    }
    changed |= remove_legacy_plugin_entries(settings);
    changed |= remove_legacy_compositor_keys(settings);
    changed
}

fn plugin_entry_id(entry: &Value) -> Option<&str> {
    match entry {
        Value::String(text) => Some(text.as_str()),
        Value::Object(map) => map.get("id").and_then(Value::as_str),
        _ => None,
    }
}

fn cleanup_legacy_plugin_list(list: &mut Vec<Value>) -> bool {
    let mut changed = false;
    let mut has_usb_drive = list
        .iter()
        .any(|entry| plugin_entry_id(entry) == Some(USB_DRIVE_WIDGET_ID));
    let mut kept = Vec::with_capacity(list.len());
    for mut entry in list.drain(..) {
        let Some(id) = plugin_entry_id(&entry).map(str::to_owned) else {
            kept.push(entry);
            continue;
        };
        if !id.starts_with("plugin:") {
            kept.push(entry);
            continue;
        }
        changed = true;
        if id != LEGACY_USB_DRIVE_PLUGIN_ID || has_usb_drive {
            continue;
        }
        match &mut entry {
            Value::String(text) => *text = USB_DRIVE_WIDGET_ID.to_owned(),
            Value::Object(map) => {
                map.insert(
                    "id".to_owned(),
                    Value::String(USB_DRIVE_WIDGET_ID.to_owned()),
                );
            }
            _ => unreachable!(),
        }
        has_usb_drive = true;
        kept.push(entry);
    }
    *list = kept;
    changed
}

fn cleanup_legacy_plugin_list_at(settings: &mut Value, pointer: &str) -> bool {
    let Some(list) = settings.pointer_mut(pointer).and_then(Value::as_array_mut) else {
        return false;
    };
    cleanup_legacy_plugin_list(list)
}

fn cleanup_legacy_plugin_widgets(widgets: &mut Value) -> bool {
    match widgets {
        Value::Array(list) => cleanup_legacy_plugin_list(list),
        Value::Object(map) => {
            let mut changed = false;
            for value in map.values_mut() {
                if let Some(list) = value.as_array_mut() {
                    changed |= cleanup_legacy_plugin_list(list);
                }
            }
            changed
        }
        _ => false,
    }
}

fn remove_legacy_plugin_entries(settings: &mut Value) -> bool {
    let mut changed = false;
    for pointer in [
        "/bar/widgets/left",
        "/bar/widgets/center",
        "/bar/widgets/right",
        "/controlCenter/shortcuts/left",
        "/controlCenter/shortcuts/right",
        "/controlCenter/cards",
        "/calendar/cards",
        "/dock/plugins",
        "/dock/taskbarWidgets/left",
        "/dock/taskbarWidgets/center",
    ] {
        changed |= cleanup_legacy_plugin_list_at(settings, pointer);
    }

    if let Some(overrides) = settings
        .pointer_mut("/bar/screenOverrides")
        .and_then(Value::as_array_mut)
    {
        for entry in overrides.iter_mut() {
            if let Some(widgets) = entry
                .as_object_mut()
                .and_then(|object| object.get_mut("widgets"))
            {
                changed |= cleanup_legacy_plugin_widgets(widgets);
            }
        }
    }

    // desktopWidgets.monitorWidgets[].widgets 逐屏清理。
    if let Some(monitors) = settings
        .pointer_mut("/desktopWidgets/monitorWidgets")
        .and_then(Value::as_array_mut)
    {
        for monitor in monitors.iter_mut() {
            if let Some(widgets) = monitor
                .as_object_mut()
                .and_then(|object| object.get_mut("widgets"))
            {
                changed |= cleanup_legacy_plugin_widgets(widgets);
            }
        }
    }
    changed
}

fn filter_legacy_compositor_list(list: &mut Vec<Value>) -> bool {
    let before = list.len();
    list.retain(|entry| {
        entry
            .as_str()
            .map(|name| !DROPPED_LEGACY_COMPOSITORS.contains(&name))
            .unwrap_or(true)
    });
    list.len() != before
}

fn cleanup_compositor_section(value: &mut Value) -> bool {
    let mut changed = false;
    match value {
        Value::Object(map) => {
            for name in DROPPED_LEGACY_COMPOSITORS {
                changed |= map.remove(*name).is_some();
            }
        }
        Value::Array(list) => {
            changed |= filter_legacy_compositor_list(list);
        }
        Value::String(name) => {
            changed = DROPPED_LEGACY_COMPOSITORS.contains(&name.as_str());
        }
        _ => {}
    }
    changed
}

fn remove_legacy_compositor_keys(settings: &mut Value) -> bool {
    let mut changed = false;

    // templates.activeTemplates 中的废弃合成器模板条目。
    if let Some(active) = settings
        .pointer_mut("/templates/activeTemplates")
        .and_then(Value::as_array_mut)
    {
        let before = active.len();
        active.retain(|entry| {
            let Some(id) = entry
                .as_object()
                .and_then(|object| object.get("id"))
                .and_then(Value::as_str)
            else {
                return true;
            };
            !DROPPED_LEGACY_COMPOSITORS.contains(&id)
        });
        changed |= active.len() != before;
    }

    // Migration40 前的旧布尔模板键（hyprland/labwc/mango）。
    if let Some(templates) = object_mut(settings, "templates") {
        for name in DROPPED_LEGACY_COMPOSITORS {
            let is_legacy_bool = templates
                .get(*name)
                .map(Value::is_boolean)
                .unwrap_or(false);
            if is_legacy_bool {
                templates.remove(*name);
                changed = true;
            }
        }
    }

    // 顶层遗留合成器配置节：只清理废弃合成器对应键，保留 niri/sway 与其他用户数据。
    let mut drop_sections: Vec<String> = Vec::new();
    if let Some(root) = settings.as_object_mut() {
        for section in ["compositor", "compositors"] {
            let mut remove_section = false;
            if let Some(value) = root.get_mut(section) {
                changed |= cleanup_compositor_section(value);
                remove_section = match value {
                    Value::Object(map) => map.is_empty(),
                    Value::Array(list) => list.is_empty(),
                    Value::String(name) => DROPPED_LEGACY_COMPOSITORS.contains(&name.as_str()),
                    _ => false,
                };
            }
            if remove_section {
                drop_sections.push(section.to_owned());
            }
        }
        for section in drop_sections {
            root.remove(&section);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use serde_json::json;

    fn apply(version: u32, mut settings: Value) -> (Value, Vec<String>) {
        let mut warnings = Vec::new();
        apply_migration(version, &mut settings, &mut warnings);
        (settings, warnings)
    }

    #[test]
    fn early_migrations_27_to_38() {
        let (v, _) = apply(27, json!({"ui": {"settingsPanelAttachToBar": false}}));
        assert_eq!(v["ui"]["settingsPanelMode"], json!("centered"));
        let (v, _) = apply(27, json!({"ui": {"settingsPanelAttachToBar": null}}));
        assert_eq!(v["ui"]["settingsPanelMode"], json!("centered"));
        let (v, _) = apply(27, json!({"ui": {}}));
        assert!(v["ui"].get("settingsPanelMode").is_none());

        let (v, _) = apply(
            28,
            json!({"bar": {"widgets": {"left": [{"id": "TaskbarGrouped"}]}}}),
        );
        assert_eq!(
            v["bar"]["widgets"]["left"][0],
            json!({
                "id": "Workspace",
                "showApplications": true,
                "labelMode": "index",
                "hideUnoccupied": false,
                "showLabelsOnlyWhenOccupied": true,
                "colorizeIcons": false
            })
        );

        let (v, _) = apply(32, json!({"systemMonitor": {"enableNvidiaGpu": null}}));
        assert_eq!(v["systemMonitor"]["enableDgpuMonitoring"], Value::Null);

        let (v, _) = apply(33, json!({}));
        assert_eq!(v["wallpaper"]["wallpaperChangeMode"], json!("random"));
        let (v, _) = apply(33, json!({"wallpaper": {"randomEnabled": false}}));
        assert_eq!(v["wallpaper"]["wallpaperChangeMode"], json!("random"));
        assert_eq!(v["wallpaper"]["randomEnabled"], json!(false));

        let (v, _) = apply(35, json!({"bar": {"transparent": false}}));
        assert!(v["bar"].get("backgroundOpacity").is_none());
        let (v, _) = apply(35, json!({"bar": {"transparent": true}}));
        assert_eq!(v["bar"]["backgroundOpacity"], json!(0));
        assert_eq!(v["bar"]["useSeparateOpacity"], json!(true));

        let (_, warnings) = apply(36, json!({}));
        assert!(warnings.iter().any(|w| w.contains("v36")));

        let (v, _) = apply(
            37,
            json!({"bar": {"widgets": {"left": [
                "WiFi",
                {"id": "WiFi", "widgetId": "WiFi", "keep": 1},
                {"id": "Other", "widgetId": "WiFi"},
                {"widgetId": "WiFi"}
            ]}}}),
        );
        let left = &v["bar"]["widgets"]["left"];
        assert_eq!(left[0], json!("Network"));
        assert_eq!(left[1], json!({"id": "Network", "widgetId": "WiFi", "keep": 1}));
        assert_eq!(left[2], json!({"id": "Other", "widgetId": "WiFi"}));
        assert_eq!(left[3], json!({"widgetId": "Network"}));

        let (v, _) = apply(
            38,
            json!({"bar": {"marginVertical": 1.5, "marginHorizontal": -0.25}}),
        );
        assert_eq!(v["bar"]["marginVertical"], json!(1.5));
        // Math.round(-4.5) 按 JS 语义取 -4（向正无穷方向取半）。
        assert_eq!(v["bar"]["marginHorizontal"], json!(-4));
    }

    #[test]
    fn migrations_40_to_50() {
        let (v, _) = apply(
            40,
            json!({"templates": {"gtk": true, "qt": false, "activeTemplates": [{"id": "qt", "enabled": true}]}}),
        );
        assert_eq!(
            v["templates"]["activeTemplates"],
            json!([{"id": "qt", "enabled": true}])
        );
        let (v, _) = apply(40, json!({"templates": {"gtk": true, "qt": false}}));
        assert_eq!(
            v["templates"]["activeTemplates"],
            json!([{"id": "gtk", "enabled": true}])
        );

        let (v, _) = apply(42, json!({"wallpaper": {}}));
        assert_eq!(v["wallpaper"]["automationEnabled"], json!(false));
        let (v, _) = apply(42, json!({"wallpaper": {"randomEnabled": true}}));
        assert_eq!(v["wallpaper"]["automationEnabled"], json!(true));
        let (v, _) = apply(42, json!({"wallpaper": {"automationEnabled": false, "randomEnabled": true}}));
        assert_eq!(v["wallpaper"]["automationEnabled"], json!(false));

        let (v, _) = apply(43, json!({"wallpaper": {"recursiveSearch": false}}));
        assert_eq!(v["wallpaper"]["viewMode"], json!("single"));
        let (v, _) = apply(43, json!({"wallpaper": {"recursiveSearch": null}}));
        assert_eq!(v["wallpaper"]["viewMode"], json!("single"));
        let (v, _) = apply(43, json!({"wallpaper": {"viewMode": "browse", "recursiveSearch": true}}));
        assert_eq!(v["wallpaper"]["viewMode"], json!("browse"));

        for (version, marker) in [(44, "v44"), (46, "v46"), (47, "v47"), (49, "v49")] {
            let (_, warnings) = apply(version, json!({}));
            assert!(warnings.iter().any(|w| w.contains(marker)));
        }
        let (v, _) = apply(45, json!({"bar": {"floating": "yes"}}));
        assert_eq!(v["bar"]["barType"], json!("floating"));
        let (v, _) = apply(45, json!({}));
        assert_eq!(v["bar"]["barType"], json!("simple"));

        let (v, _) = apply(
            48,
            json!({"notifications": {"batteryWarningThreshold": null, "batteryCriticalThreshold": 7}}),
        );
        assert_eq!(v["systemMonitor"]["batteryWarningThreshold"], Value::Null);
        assert_eq!(v["systemMonitor"]["batteryCriticalThreshold"], json!(7));
        let (v, _) = apply(48, json!({"notifications": {}}));
        assert!(v.get("systemMonitor").is_none());

        let (v, _) = apply(
            50,
            json!({"general": {"keybinds": {"keyUp": "Up", "keyDown": ["Down"], "keyEnter": "Return"}}}),
        );
        assert_eq!(v["general"]["keybinds"]["keyUp"], json!(["Up"]));
        assert_eq!(v["general"]["keybinds"]["keyDown"], json!(["Down"]));
        assert_eq!(v["general"]["keybinds"]["keyEnter"], json!(["Return"]));
    }

    #[test]
    fn migrations_53_to_68() {
        let (v, _) = apply(
            53,
            json!({"sessionMenu": {"powerOptions": [
                {"action": "lock"},
                {"action": "shutdown"},
                {"action": "custom"}
            ]}}),
        );
        let options = &v["sessionMenu"]["powerOptions"];
        assert_eq!(options[0]["keybind"], json!("1"));
        assert_eq!(options[1]["keybind"], json!("6"));
        assert!(options[2].get("keybind").is_none());
        let (v, _) = apply(
            53,
            json!({"sessionMenu": {"powerOptions": [
                {"action": "lock", "keybind": "9"},
                {"action": "shutdown"}
            ]}}),
        );
        assert_eq!(v["sessionMenu"]["powerOptions"][0]["keybind"], json!("9"));
        assert!(v["sessionMenu"]["powerOptions"][1].get("keybind").is_none());

        let (v, _) = apply(
            54,
            json!({"general": {"keybinds": {"keyEnter": ["Return"]}}}),
        );
        assert_eq!(v["general"]["keybinds"]["keyEnter"], json!(["Return", "Enter"]));
        let (v, _) = apply(
            54,
            json!({"general": {"keybinds": {"keyEnter": ["Return", "Enter"]}}}),
        );
        assert_eq!(v["general"]["keybinds"]["keyEnter"], json!(["Return", "Enter"]));
        let (v, _) = apply(
            54,
            json!({"general": {"keybinds": {"keyEnter": ["Return", "Tab", "Enter"]}}}),
        );
        assert_eq!(
            v["general"]["keybinds"]["keyEnter"],
            json!(["Return", "Tab", "Enter"])
        );

        let (v, _) = apply(55, json!({"controlCenter": {}}));
        assert!(v.get("bar").is_none());
        let (v, _) = apply(57, json!({"audio": {"cavaFrameRate": 12}}));
        assert_eq!(v["audio"]["spectrumFrameRate"], json!(12));
        let (v, _) = apply(58, json!({"dock": {"dockType": "static"}}));
        assert_eq!(v["dock"]["dockType"], json!("attached"));
        let (v, _) = apply(58, json!({"dock": {"dockType": "floating"}}));
        assert_eq!(v["dock"]["dockType"], json!("floating"));

        let (v, _) = apply(59, json!({"wallpaper": {"transitionType": "none"}}));
        assert_eq!(v["wallpaper"]["transitionType"], json!([]));
        let (v, _) = apply(59, json!({"wallpaper": {"transitionType": "fade"}}));
        assert_eq!(v["wallpaper"]["transitionType"], json!(["fade"]));
        let (v, _) = apply(59, json!({"wallpaper": {"transitionType": 5}}));
        assert_eq!(v["wallpaper"]["transitionType"], json!(5));

        let (v, _) = apply(
            60,
            json!({"bar": {"widgets": {"left": [
                {"id": "Launcher"},
                {"id": "Taskbar"},
                {"id": "Network"},
                {"noId": true}
            ]}}}),
        );
        assert_eq!(v["dock"]["mode"], json!("efficient"));
        assert_eq!(v["dock"]["enabled"], json!(true));
        assert_eq!(v["dock"]["position"], json!("top"));
        assert_eq!(v["dock"]["hideMode"], json!("keep-showing"));
        assert_eq!(v["dock"]["iconSize"], json!(30));
        assert_eq!(v["dock"]["plugins"], json!([{"id": "Network"}]));
        let (v, _) = apply(60, json!({"bar": {"displayMode": "auto_hide", "density": "spacious"}}));
        assert_eq!(v["dock"]["hideMode"], json!("keep-hidden"));
        assert_eq!(v["dock"]["iconSize"], json!(48));
        assert!(v["dock"].get("plugins").is_none());
        let (v, _) = apply(60, json!({"bar": {"position": "left", "density": "comfortable"}}));
        assert_eq!(v["dock"]["position"], json!("left"));
        assert_eq!(v["dock"]["iconSize"], json!(36));

        let (v, _) = apply(61, json!({}));
        assert_eq!(v["dock"]["windowPreviews"], json!(true));
        let (v, _) = apply(62, json!({}));
        assert_eq!(v["appLauncher"], json!({"mode": "fullscreen", "displayMode": "free", "iconRatio": 0.5}));

        let (v, _) = apply(
            63,
            json!({"osd": {"location": "bottom"}, "notifications": {"normalUrgencyDuration": 8}}),
        );
        assert_eq!(v["osd"]["location"], json!("bottom_center"));
        assert_eq!(v["notifications"]["normalUrgencyDuration"], json!(5));
        let (v, _) = apply(
            63,
            json!({"osd": {"location": "top"}, "notifications": {"normalUrgencyDuration": 6}}),
        );
        assert_eq!(v["osd"]["location"], json!("top"));
        assert_eq!(v["notifications"]["normalUrgencyDuration"], json!(6));

        let (v, _) = apply(64, json!({"ui": {"settingsPanelMode": "attached"}}));
        assert_eq!(v["ui"]["settingsPanelMode"], json!("controlCenter"));
        let (v, _) = apply(64, json!({"ui": {"settingsPanelMode": "floating"}}));
        assert_eq!(v["ui"]["settingsPanelMode"], json!("floating"));

        let (v, _) = apply(
            65,
            json!({"general": {"keep": 1}, "location": {"weatherTaliaMascotAlways": true}}),
        );
        assert_eq!(v["general"]["keep"], json!(1));
        assert!(v["location"].get("weatherTaliaMascotAlways").is_none());
        let (v, _) = apply(66, json!({"location": {"weatherMascotAlways": true, "weatherTaliaMascotAlways": true, "keep": 1}}));
        assert_eq!(v["location"], json!({"keep": 1}));
        let (v, _) = apply(67, json!({"general": {"showSessionButtonsOnLockScreen": true, "showHibernateOnLockScreen": true, "keep": 1}}));
        assert_eq!(v["general"], json!({"keep": 1}));
        let (v, _) = apply(68, json!({"dock": {"windowPreviews": true, "keep": 1}}));
        assert_eq!(v["dock"], json!({"keep": 1}));
    }

    #[test]
    fn migrations_70_to_86() {
        let (v, _) = apply(70, json!({"dock": {"displayMode": "auto_hide"}}));
        assert_eq!(v["dock"]["hideMode"], json!("keep-hidden"));
        assert_eq!(v["dock"]["displayMode"], json!("auto_hide"));
        let (v, _) = apply(70, json!({"dock": {"displayMode": "auto_hide", "hideMode": "custom"}}));
        assert_eq!(v["dock"]["hideMode"], json!("custom"));
        let (v, _) = apply(
            70,
            json!({"bar": {"position": "bottom", "monitors": ["DP-1"]}, "dock": {}}),
        );
        assert_eq!(v["dock"]["position"], json!("bottom"));
        assert_eq!(v["dock"]["monitors"], json!(["DP-1"]));
        let (v, _) = apply(
            70,
            json!({"bar": {"position": "bottom", "monitors": ["DP-1"]}, "dock": {"position": "left", "monitors": ["HDMI-1"]}}),
        );
        assert_eq!(v["dock"]["position"], json!("left"));
        assert_eq!(v["dock"]["monitors"], json!(["HDMI-1"]));

        let (v, _) = apply(72, json!({"ui": {"settingsPanelMode": "floating"}}));
        assert_eq!(v["ui"]["settingsPanelMode"], json!("controlCenter"));
        let (v, _) = apply(72, json!({}));
        assert_eq!(v["ui"]["settingsPanelMode"], json!("controlCenter"));

        let (v, _) = apply(
            73,
            json!({"bar": {"displayMode": "weird", "position": "center"}}),
        );
        assert_eq!(v["bar"]["displayMode"], json!("always_visible"));
        assert_eq!(v["bar"]["position"], json!("top"));
        let (v, _) = apply(73, json!({"bar": {}}));
        assert_eq!(v["bar"], json!({}));
        let (v, _) = apply(
            73,
            json!({"bar": {"displayMode": "auto_hide", "position": "left"}}),
        );
        assert_eq!(v["bar"]["displayMode"], json!("auto_hide"));
        assert_eq!(v["bar"]["position"], json!("left"));

        let (v, _) = apply(74, json!({}));
        assert_eq!(v["notifications"]["doNotDisturb"], json!(false));
        assert_eq!(v["network"]["ethernetDetailsViewMode"], json!("grid"));
        let (v, _) = apply(
            74,
            json!({"notifications": {"doNotDisturb": true}, "network": {"ethernetDetailsViewMode": "list"}}),
        );
        assert_eq!(v["notifications"]["doNotDisturb"], json!(true));
        assert_eq!(v["network"]["ethernetDetailsViewMode"], json!("list"));

        let (v, _) = apply(
            76,
            json!({"ui": {"panelBackgroundOpacity": 0.4}, "general": {"dimmerOpacity": 0.2}}),
        );
        assert_eq!(v["ui"]["panelBackgroundOpacity"], json!(0.65));
        assert_eq!(v["general"]["dimmerOpacity"], json!(0.35));
        assert_eq!(v["ui"]["popupOpacity"], json!(1.0));
        assert_eq!(v["dock"]["backgroundOpacity"], json!(1.0));
        let (v, _) = apply(
            76,
            json!({"ui": {"panelBackgroundOpacity": 0.5}, "general": {"dimmerOpacity": 0.3}}),
        );
        assert_eq!(v["ui"]["panelBackgroundOpacity"], json!(0.5));
        assert_eq!(v["general"]["dimmerOpacity"], json!(0.3));

        let (v, _) = apply(77, json!({"dock": {}}));
        assert_eq!(v["dock"]["pluginSpacing"], json!(4));
        assert_eq!(v["dock"]["fusedPlugins"], json!(false));
        let (v, _) = apply(77, json!({"dock": {"pluginSpacing": 8, "fusedPlugins": true}}));
        assert_eq!(v["dock"]["pluginSpacing"], json!(8));
        assert_eq!(v["dock"]["fusedPlugins"], json!(true));

        let (v, _) = apply(
            78,
            json!({
                "general": {"compactLockScreen": true, "keep": 1},
                "sessionMenu": {"position": "x", "showHeader": true, "largeButtonsStyle": true, "largeButtonsLayout": "x", "keep": 2},
                "controlCenter": {"position": "right", "keep": 3}
            }),
        );
        assert_eq!(v["general"], json!({"keep": 1}));
        assert_eq!(v["sessionMenu"], json!({"keep": 2}));
        assert_eq!(v["controlCenter"], json!({"keep": 3}));

        let (v, _) = apply(79, json!({}));
        assert_eq!(v["bar"]["rightClickAction"], json!("controlCenter"));
        assert_eq!(v["bar"]["rightClickFollowMouse"], json!(true));
        assert_eq!(v["bar"]["rightClickCommand"], json!(""));
        let (v, _) = apply(
            79,
            json!({"bar": {"rightClickAction": "command", "rightClickFollowMouse": false, "rightClickCommand": "echo"}}),
        );
        assert_eq!(v["bar"]["rightClickAction"], json!("command"));
        assert_eq!(v["bar"]["rightClickFollowMouse"], json!(false));
        assert_eq!(v["bar"]["rightClickCommand"], json!("echo"));

        let (v, _) = apply(81, json!({"bar": {"barType": "floating", "floating": false}}));
        assert_eq!(v["bar"]["barType"], json!("simple"));
        assert_eq!(v["bar"]["floating"], json!(true));
        let (v, _) = apply(81, json!({"bar": {"barType": "weird"}}));
        assert_eq!(v["bar"]["barType"], json!("simple"));
        assert_eq!(v["bar"]["floating"], json!(false));
        let (v, _) = apply(81, json!({"bar": {"barType": "framed", "floating": true}}));
        assert_eq!(v["bar"]["barType"], json!("framed"));
        assert_eq!(v["bar"]["floating"], json!(true));
        let (v, _) = apply(81, json!({}));
        assert_eq!(v["bar"]["floating"], json!(false));
        assert!(v["bar"].get("barType").is_none());

        let (v, _) = apply(
            82,
            json!({"controlCenter": {"cards": [
                {"id": "profile-card", "enabled": false},
                {"id": "brightness-card", "enabled": true},
                {"id": "brightness-card", "enabled": false}
            ]}}),
        );
        assert_eq!(v["controlCenter"]["cards"][0]["enabled"], json!(false));
        assert_eq!(v["controlCenter"]["cards"][1]["enabled"], json!(true));
        assert_eq!(v["controlCenter"]["cards"][2]["enabled"], json!(true));
        let (v, _) = apply(
            83,
            json!({"controlCenter": {"cards": [{"id": "brightness-card"}]}}),
        );
        assert_eq!(v["controlCenter"]["cards"][0]["enabled"], json!(true));

        let (v, _) = apply(
            85,
            json!({"dock": {"plugins": [{"id": "Clock"}, {"id": "Trash"}]}}),
        );
        assert_eq!(
            v["dock"]["plugins"],
            json!([
                {"id": "Clock"},
                {"id": "plugin:usb-drive-manager"},
                {"id": "Trash"}
            ])
        );
        let (v, _) = apply(
            85,
            json!({"dock": {"plugins": [{"id": "plugin:usb-drive-manager"}, {"id": "Trash"}]}}),
        );
        assert_eq!(
            v["dock"]["plugins"],
            json!([{"id": "plugin:usb-drive-manager"}, {"id": "Trash"}])
        );
        let (v, _) = apply(85, json!({"dock": {"plugins": []}}));
        assert_eq!(v["dock"]["plugins"], json!([{"id": "plugin:usb-drive-manager"}]));
        let (v, _) = apply(85, json!({"dock": {}}));
        assert_eq!(v["dock"], json!({}));
    }

    #[test]
    fn migration86_removes_clipboard_watch_command_keys() {
        let (v, _) = apply(
            86,
            json!({"appLauncher": {
                "clipboardWatchTextCommand": "wl-paste --type text --watch x",
                "clipboardWatchImageCommand": "wl-paste --type image --watch x",
                "mode": "fullscreen",
                "keep": 1
            }}),
        );
        assert_eq!(
            v["appLauncher"],
            json!({"mode": "fullscreen", "keep": 1})
        );
        // appLauncher 缺失或不是对象时保持原样，不 panic。
        let (v, _) = apply(86, json!({"keep": 1}));
        assert_eq!(v, json!({"keep": 1}));
        let (v, _) = apply(86, json!({"appLauncher": null}));
        assert_eq!(v, json!({"appLauncher": null}));
    }

    #[test]
    fn migration87_replaces_usb_drive_dedupes_and_removes_legacy_plugins_and_compositors() {
        let mut settings = json!({
            "plugins": {"autoUpdate": true, "notifyUpdates": false},
            "dock": {"plugins": [
                {"id": "plugin:usb-drive-manager", "extra": 1},
                {"id": "UsbDrive"},
                {"id": "plugin:niri-overview-launcher"},
                {"id": "Trash"}
            ]},
            "bar": {
                "widgets": {
                    "left": ["plugin:niri-overview-launcher", "Network"],
                    "center": [{"id": "plugin:usb-drive-manager"}],
                    "right": [{"id": "UsbDrive"}, {"id": "plugin:usb-drive-manager"}]
                },
                "screenOverrides": [{
                    "name": "DP-1",
                    "widgets": {
                        "left": [{"id": "plugin:usb-drive-manager"}],
                        "right": [{"id": "plugin:other"}, {"id": "Clock"}]
                    }
                }]
            },
            "controlCenter": {"shortcuts": {
                "left": [{"id": "plugin:niri-overview-launcher"}, {"id": "CustomButton"}],
                "right": [{"id": "plugin:usb-drive-manager"}]
            }},
            "desktopWidgets": {"monitorWidgets": [{
                "name": "DP-1",
                "widgets": [{"id": "plugin:usb-drive-manager"}, {"id": "plugin:other"}, {"id": "Clock"}]
            }]},
            "compositor": "hyprland",
            "compositors": ["hyprland", "sway"],
            "unknown": {"keep": true}
        });
        assert!(cleanup_legacy_plugins_and_compositors(&mut settings));
        assert!(settings.get("plugins").is_none());
        assert_eq!(
            settings["dock"]["plugins"],
            json!([{"id": "UsbDrive"}, {"id": "Trash"}])
        );
        assert_eq!(settings["bar"]["widgets"]["left"], json!(["Network"]));
        assert_eq!(
            settings["bar"]["widgets"]["center"],
            json!([{"id": "UsbDrive"}])
        );
        assert_eq!(
            settings["bar"]["widgets"]["right"],
            json!([{"id": "UsbDrive"}])
        );
        assert_eq!(
            settings["bar"]["screenOverrides"][0]["widgets"]["left"],
            json!([{"id": "UsbDrive"}])
        );
        assert_eq!(
            settings["bar"]["screenOverrides"][0]["widgets"]["right"],
            json!([{"id": "Clock"}])
        );
        assert_eq!(
            settings["controlCenter"]["shortcuts"]["left"],
            json!([{"id": "CustomButton"}])
        );
        assert_eq!(
            settings["controlCenter"]["shortcuts"]["right"],
            json!([{"id": "UsbDrive"}])
        );
        assert_eq!(
            settings["desktopWidgets"]["monitorWidgets"][0]["widgets"],
            json!([{"id": "UsbDrive"}, {"id": "Clock"}])
        );
        assert!(settings.get("compositor").is_none());
        assert_eq!(settings["compositors"], json!(["sway"]));
        assert_eq!(settings["unknown"], json!({"keep": true}));
        // 幂等：已清理的配置再次清理不产生改动。
        assert!(!cleanup_legacy_plugins_and_compositors(&mut settings));

        let mut keep_niri = json!({"compositor": {"niri": true}});
        assert!(!cleanup_legacy_plugins_and_compositors(&mut keep_niri));
        assert_eq!(keep_niri["compositor"], json!({"niri": true}));
    }

    #[test]
    fn migration87_runs_in_chain_from_v86() {
        let mut settings = json!({
            "settingsVersion": 86,
            "dock": {"plugins": [{"id": "plugin:usb-drive-manager"}, {"id": "plugin:x"}]},
            "plugins": {"autoUpdate": true}
        });
        let report = migrate_value(&mut settings);
        assert_eq!(report.from_version, 86);
        assert_eq!(report.to_version, 87);
        assert_eq!(report.applied_versions, vec![87]);
        assert_eq!(settings["settingsVersion"], json!(87));
        assert_eq!(
            settings["dock"]["plugins"],
            json!([{"id": "UsbDrive"}])
        );
        assert!(settings.get("plugins").is_none());
    }

    #[test]
    fn settings_version_parsing_is_lenient() {
        assert_eq!(read_settings_version(&json!({})), 0);
        assert_eq!(read_settings_version(&json!({"settingsVersion": 84})), 84);
        assert_eq!(read_settings_version(&json!({"settingsVersion": 84.0})), 84);
        assert_eq!(read_settings_version(&json!({"settingsVersion": 84.5})), 0);
        assert_eq!(read_settings_version(&json!({"settingsVersion": -1})), 0);
        assert_eq!(read_settings_version(&json!({"settingsVersion": "84"})), 0);
        let (version, valid) = read_migration_version(&json!({"settingsVersion": "84"}));
        assert_eq!(version, 84);
        assert!(valid);
        let (version, valid) = read_migration_version(&json!({"settingsVersion": -1}));
        assert_eq!(version, 0);
        assert!(!valid);
    }
}
